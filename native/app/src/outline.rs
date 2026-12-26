//! The Outline block: the functions and classes of the file in front, as a tree.
//!
//! The names come from the file's language server. A file without one gets a simpler outline,
//! read from its text (`lsp::outline_from_text`). A click goes to the line of a name, and the
//! entry the cursor is inside is marked.
//!
//! The block follows the editor block. It looks anew when another file comes to the front,
//! and a short moment after the text stops changing. While nobody can see it, it asks nothing.

use crate::blocks::BlockView;
use crate::editor_area::EditorArea;
use crate::hub::{self, Note};
use crate::language::{Asked, LanguageEvent};
use crate::theme::Theme;
use gpui::{AnyElement, Context, Entity, EntityId, ScrollStrategy, Subscription, Task, UniformListScrollHandle, Window, div, prelude::*, px, uniform_list};
use lsp::Symbol;
use std::ops::Range;
use std::path::PathBuf;
use std::time::Duration;

/// How long the text must be left alone before the outline is made anew.
const PAUSE: Duration = Duration::from_millis(300);

/// Which text an outline is of. When this is the same, the outline is too.
#[derive(Clone, PartialEq)]
struct Source {
    tab: EntityId,
    /// None for a text that has no file yet.
    path: Option<PathBuf>,
    version: u64,
}

pub struct OutlineArea {
    /// The editor block: where the file in front is.
    editor: Entity<EditorArea>,
    /// The text in front, as last seen. None when no file is open.
    source: Option<Source>,
    symbols: Vec<Symbol>,
    /// Whether `symbols` came from the language server and not from a reading of the text.
    from_server: bool,
    /// One quiet line above the list: why it is not what a language server would say.
    remark: Option<&'static str>,
    /// The entry the cursor is inside.
    marked: Option<usize>,
    /// The question that is with the server. An answer with another number is for a text that
    /// is no longer in front, or not in front as it was, and is dropped.
    asked: Option<u64>,
    /// Raised when the block is drawn, lowered after each look. So a block that nobody can see
    /// looks once more at most, and then only notes that it is `stale`; being drawn again
    /// makes it look.
    seen: bool,
    stale: bool,
    /// The look that waits for the text to rest. A new one in its place cancels it.
    waits: Option<Task<()>>,
    scroll: UniformListScrollHandle,
    _subscriptions: Vec<Subscription>,
}

impl OutlineArea {
    pub fn new(editor: Entity<EditorArea>, cx: &mut Context<Self>) -> Self {
        // The editor block says that something changed for the cursor, the text and the tabs.
        let mut subscriptions = vec![cx.observe(&editor, |area, _, cx| area.follow(cx))];
        if let Some(language) = editor.read(cx).language().cloned() {
            subscriptions.push(cx.subscribe(&language, |area, _, event: &LanguageEvent, cx| {
                if let LanguageEvent::Outline { id, symbols } = event {
                    area.take_answer(*id, symbols, cx);
                }
            }));
            // Whether there is a server has changed: it is gone, or known to be there now.
            subscriptions.push(cx.observe(&language, |area, _, cx| area.look_after(Duration::ZERO, cx)));
        }
        Self {
            editor,
            source: None,
            symbols: Vec::new(),
            from_server: false,
            remark: None,
            marked: None,
            asked: None,
            seen: false,
            stale: true,
            waits: None,
            scroll: UniformListScrollHandle::new(),
            _subscriptions: subscriptions,
        }
    }

    fn source_now(&self, cx: &Context<Self>) -> Option<Source> {
        let editor = self.editor.read(cx).active_editor()?;
        let view = editor.read(cx);
        Some(Source { tab: editor.entity_id(), path: view.path.clone(), version: view.buffer.version() })
    }

    /// Something changed in the editor block: maybe only the cursor's place.
    fn follow(&mut self, cx: &mut Context<Self>) {
        let now = self.source_now(cx);
        if now == self.source {
            self.mark(cx);
            return;
        }
        let file = |source: &Option<Source>| source.as_ref().map(|source| (source.tab, source.path.clone()));
        let same_file = file(&now) == file(&self.source);
        if !same_file {
            // The names of another file must not stand there, not even for a moment.
            self.symbols.clear();
            self.from_server = false;
            self.remark = None;
            self.marked = None;
            cx.notify();
        }
        self.source = now;
        self.asked = None;
        self.look_after(if same_file { PAUSE } else { Duration::ZERO }, cx);
    }

    fn look_after(&mut self, wait: Duration, cx: &mut Context<Self>) {
        if !self.seen {
            self.stale = true;
            return;
        }
        self.waits = Some(cx.spawn(async move |area, cx| {
            cx.background_executor().timer(wait).await;
            let _ = area.update(cx, |area, cx| area.look(cx));
        }));
    }

    /// Makes the outline of the text in front.
    fn look(&mut self, cx: &mut Context<Self>) {
        self.seen = false;
        self.stale = false;
        cx.notify();
        self.source = self.source_now(cx);
        self.asked = None;
        let Some(source) = self.source.clone() else { return };
        let language = self.editor.read(cx).language().cloned();
        let asked = match (language, &source.path) {
            (Some(language), Some(path)) => language.update(cx, |language, _| language.ask_outline(path)),
            _ => Asked::NoHelper,
        };
        match asked {
            Asked::Question(id) => {
                self.asked = Some(id);
                // Names a server gave stay until its new answer is in. Without any, there is
                // something to see already while a server is still starting.
                if !self.from_server {
                    self.read_text(None, cx);
                }
            }
            Asked::NotYet => self.read_text(None, cx),
            Asked::NoHelper => self.read_text(Some("No language helper: read from the text"), cx),
        }
    }

    fn take_answer(&mut self, id: u64, symbols: &[Symbol], cx: &mut Context<Self>) {
        if self.asked != Some(id) {
            return;
        }
        self.asked = None;
        if symbols.is_empty() {
            self.read_text(Some("The language helper named nothing: read from the text"), cx);
            return;
        }
        self.show(symbols.to_vec(), true, None, cx);
    }

    /// The outline without a server.
    fn read_text(&mut self, remark: Option<&'static str>, cx: &mut Context<Self>) {
        let text = self.editor.read(cx).front_text(cx).unwrap_or_default();
        self.show(lsp::outline_from_text(&text), false, remark, cx);
    }

    fn show(&mut self, symbols: Vec<Symbol>, from_server: bool, remark: Option<&'static str>, cx: &mut Context<Self>) {
        self.symbols = symbols;
        self.from_server = from_server;
        self.remark = remark;
        self.mark(cx);
        cx.notify();
    }

    /// Marks the entry the cursor is inside, and keeps it in view.
    fn mark(&mut self, cx: &mut Context<Self>) {
        let place = self.editor.read(cx).active_editor().map(|editor| editor.read(cx).cursor_place());
        let marked = place.and_then(|place| lsp::entry_at(&self.symbols, place));
        // Only when it is another entry: someone who scrolled the list by hand is left in peace.
        if marked != self.marked {
            self.marked = marked;
            if let Some(ix) = marked {
                self.scroll.scroll_to_item(ix, ScrollStrategy::Nearest);
            }
            cx.notify();
        }
    }

    /// A click on an entry: the editor goes to its line.
    fn go_to(&mut self, ix: usize, cx: &mut Context<Self>) {
        let (Some(symbol), Some(source)) = (self.symbols.get(ix), &self.source) else { return };
        let line = symbol.line + 1;
        match &source.path {
            Some(path) => hub::post(Note::OpenFile(path.clone(), Some(line)), cx),
            // A text without a file has no name a note could carry.
            None => {
                if let Some(editor) = self.editor.read(cx).active_editor().cloned() {
                    editor.update(cx, |editor, cx| editor.go_to_line(line, cx));
                }
            }
        }
    }

    fn draw_row(&self, ix: usize, theme: &Theme, cx: &mut Context<Self>) -> Option<AnyElement> {
        let symbol = self.symbols.get(ix)?;
        let is_marked = self.marked == Some(ix);
        let row = div()
            .id(("outline-row", ix))
            .w_full()
            .h(px(theme.row_height))
            .flex()
            .items_center()
            .gap(px(theme.space(1.)))
            .pl(px(theme.space(3.) * (symbol.depth as f32 + 1.)))
            .pr(px(theme.space(2.)))
            .text_color(if is_marked { theme.ink } else { theme.ink_2 })
            .when(is_marked, |row| row.bg(theme.active))
            .when(!is_marked, |row| row.hover(|style| style.bg(theme.hover)))
            .on_click(cx.listener(move |area, _, _, cx| area.go_to(ix, cx)))
            // A slot of one width, so that the names line up whatever the letter.
            .child(div().w(px(theme.space(4.))).flex_none().text_color(theme.ink_3).child(symbol.kind.letter()))
            .child(div().flex_1().min_w_0().truncate().child(symbol.name.clone()));
        Some(row.into_any_element())
    }
}

/// A few quiet words in the middle of a block that has nothing to show. They may wrap: a
/// narrow column must still show all of them.
pub fn hint(text: &'static str, theme: &Theme) -> AnyElement {
    div()
        .flex_1()
        .min_h_0()
        .flex()
        .flex_col()
        .justify_center()
        .p(px(theme.space(4.)))
        .child(div().w_full().text_center().text_color(theme.ink_3).child(text))
        .into_any_element()
}

impl BlockView for OutlineArea {}

impl Render for OutlineArea {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // Being drawn means being on screen: what was put off while it was not is done now.
        self.seen = true;
        if std::mem::take(&mut self.stale) {
            self.look_after(Duration::ZERO, cx);
        }
        let theme = cx.global::<Theme>().clone();
        let remark = self.remark.map(|remark| {
            div().h(px(theme.row_height)).flex_none().flex().items_center().px(px(theme.space(3.))).text_color(theme.ink_3).child(div().min_w_0().truncate().child(remark))
        });
        let body = if self.source.is_none() {
            hint("No file is open", &theme)
        } else if self.symbols.is_empty() {
            hint("No functions or classes found", &theme)
        } else {
            // Only the rows in view are built, however many names the file has.
            let rows = cx.processor(|area: &mut Self, range: Range<usize>, _window, cx| {
                let theme = cx.global::<Theme>().clone();
                range.filter_map(|ix| area.draw_row(ix, &theme, cx)).collect::<Vec<_>>()
            });
            uniform_list("outline-rows", self.symbols.len(), rows).track_scroll(&self.scroll).flex_1().min_h_0().into_any_element()
        };
        // No background of its own: the template may want to show something through the block.
        div().size_full().flex().flex_col().font_family(theme.ui_font.clone()).text_size(px(theme.ui_size)).children(remark).child(body)
    }
}
