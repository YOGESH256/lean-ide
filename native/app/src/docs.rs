//! The Docs block: help for whatever the cursor is on.
//!
//! A short moment after the cursor rests, the file's language server is asked what it knows
//! about that place, and the answer is shown as text: paragraphs, and code in the code font.
//! While nobody can see the block, it asks nothing.

use crate::blocks::BlockView;
use crate::editor_area::EditorArea;
use crate::language::{Asked, LanguageEvent};
use crate::outline::hint;
use crate::theme::Theme;
use gpui::{Context, Entity, EntityId, ScrollHandle, SharedString, Subscription, Task, Window, div, point, prelude::*, px};
use lsp::Help;
use std::path::PathBuf;
use std::time::Duration;

/// How long the cursor must rest before the server is asked.
const REST: Duration = Duration::from_millis(200);
/// Help for the place before stays on screen until the new help is in, so that nothing
/// flickers while the cursor moves. When the answer takes longer than this, it is taken away:
/// by then it looks like help for the place the cursor is on now.
const SLOW: Duration = Duration::from_secs(1);

/// The place that help is asked for.
#[derive(Clone, PartialEq)]
struct Spot {
    tab: EntityId,
    /// None for a text that has no file yet.
    path: Option<PathBuf>,
    version: u64,
    cursor: lsp::Place,
}

/// What the block shows.
enum Shown {
    NoFile,
    NoHelper,
    /// The server was asked and has not answered.
    Waiting,
    /// The answer; empty when nothing is known.
    Known(Vec<Part>),
}

/// One part of the help, ready to be drawn.
struct Part {
    text: SharedString,
    is_code: bool,
}

pub struct DocsArea {
    /// The editor block: where the file in front is.
    editor: Entity<EditorArea>,
    /// The place the cursor is at, as last seen. None when no file is open.
    spot: Option<Spot>,
    shown: Shown,
    /// The question that is with the server. An answer with another number is for a place the
    /// cursor has left, and is dropped.
    asked: Option<u64>,
    /// Raised when the block is drawn, lowered after each look. So a block that nobody can see
    /// asks once more at most, and then only notes that it is `stale`; being drawn again makes
    /// it ask.
    seen: bool,
    stale: bool,
    /// The look that waits for the cursor to rest. A new one in its place cancels it.
    waits: Option<Task<()>>,
    scroll: ScrollHandle,
    _subscriptions: Vec<Subscription>,
}

impl DocsArea {
    pub fn new(editor: Entity<EditorArea>, cx: &mut Context<Self>) -> Self {
        // The editor block says that something changed for the cursor, the text and the tabs.
        let mut subscriptions = vec![cx.observe(&editor, |area, _, cx| area.follow(cx))];
        if let Some(language) = editor.read(cx).language().cloned() {
            subscriptions.push(cx.subscribe(&language, |area, _, event: &LanguageEvent, cx| {
                if let LanguageEvent::Help { id, parts } = event {
                    area.take_answer(*id, parts, cx);
                }
            }));
            // Whether there is a server has changed: it is gone, or known to be there now.
            subscriptions.push(cx.observe(&language, |area, _, cx| area.look_after(Duration::ZERO, cx)));
        }
        Self { editor, spot: None, shown: Shown::NoFile, asked: None, seen: false, stale: true, waits: None, scroll: ScrollHandle::new(), _subscriptions: subscriptions }
    }

    fn spot_now(&self, cx: &Context<Self>) -> Option<Spot> {
        let editor = self.editor.read(cx).active_editor()?;
        let view = editor.read(cx);
        Some(Spot { tab: editor.entity_id(), path: view.path.clone(), version: view.buffer.version(), cursor: view.cursor_place() })
    }

    /// Something changed in the editor block. Only another place, or another text, matters.
    fn follow(&mut self, cx: &mut Context<Self>) {
        let now = self.spot_now(cx);
        if now == self.spot {
            return;
        }
        self.spot = now;
        self.asked = None;
        self.look_after(REST, cx);
    }

    fn look_after(&mut self, wait: Duration, cx: &mut Context<Self>) {
        if !self.seen {
            self.stale = true;
            return;
        }
        self.waits = Some(cx.spawn(async move |area, cx| {
            cx.background_executor().timer(wait).await;
            if area.update(cx, |area, cx| area.look(cx)).is_err() {
                return;
            }
            cx.background_executor().timer(SLOW).await;
            let _ = area.update(cx, |area, cx| {
                if area.asked.is_some() {
                    area.show(Shown::Waiting, cx);
                }
            });
        }));
    }

    /// Asks about the place the cursor is at.
    fn look(&mut self, cx: &mut Context<Self>) {
        self.seen = false;
        self.stale = false;
        cx.notify();
        self.spot = self.spot_now(cx);
        self.asked = None;
        let Some(spot) = self.spot.clone() else {
            self.show(Shown::NoFile, cx);
            return;
        };
        let language = self.editor.read(cx).language().cloned();
        let asked = match (language, &spot.path) {
            (Some(language), Some(path)) => language.update(cx, |language, _| language.ask_help(path, spot.cursor)),
            _ => Asked::NoHelper,
        };
        match asked {
            Asked::Question(id) => {
                self.asked = Some(id);
                // From having no help at all there is nothing worth keeping on screen.
                if !matches!(self.shown, Shown::Known(_)) {
                    self.show(Shown::Waiting, cx);
                }
            }
            Asked::NotYet => self.show(Shown::Waiting, cx),
            Asked::NoHelper => self.show(Shown::NoHelper, cx),
        }
    }

    fn take_answer(&mut self, id: u64, parts: &[Help], cx: &mut Context<Self>) {
        if self.asked != Some(id) {
            return;
        }
        self.asked = None;
        let parts = parts.iter().map(|part| match part {
            Help::Text(text) => Part { text: text.clone().into(), is_code: false },
            Help::Code(text) => Part { text: text.clone().into(), is_code: true },
        });
        self.show(Shown::Known(parts.collect()), cx);
    }

    fn show(&mut self, shown: Shown, cx: &mut Context<Self>) {
        // The same help again (the cursor moved inside one word) stays where it was scrolled to.
        let same = match (&self.shown, &shown) {
            (Shown::Known(old), Shown::Known(new)) => old.iter().map(|part| &part.text).eq(new.iter().map(|part| &part.text)),
            _ => false,
        };
        if !same {
            self.scroll.set_offset(point(px(0.), px(0.)));
        }
        self.shown = shown;
        cx.notify();
    }
}

impl BlockView for DocsArea {}

impl Render for DocsArea {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // Being drawn means being on screen: what was put off while it was not is done now.
        self.seen = true;
        if std::mem::take(&mut self.stale) {
            self.look_after(Duration::ZERO, cx);
        }
        let theme = cx.global::<Theme>();
        let body = match &self.shown {
            Shown::NoFile => hint("No file is open", theme),
            Shown::NoHelper => hint("This file has no language helper", theme),
            Shown::Waiting => hint("Asking the language helper…", theme),
            Shown::Known(parts) if parts.is_empty() => hint("Nothing known about this", theme),
            Shown::Known(parts) => {
                let parts = parts.iter().map(|part| {
                    let shown = div().w_full().flex_none();
                    // Long lines wrap, those of code too: nothing is hidden past the edge.
                    if part.is_code {
                        shown.font_family(theme.mono_font.clone()).text_size(px(theme.font_size)).text_color(theme.ink).child(part.text.clone())
                    } else {
                        shown.text_color(theme.ink_2).child(part.text.clone())
                    }
                });
                div()
                    .id("docs-text")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .track_scroll(&self.scroll)
                    .flex()
                    .flex_col()
                    .gap(px(theme.space(2.)))
                    .p(px(theme.space(3.)))
                    .children(parts)
                    .into_any_element()
            }
        };
        // No background of its own: the template may want to show something through the block.
        div().size_full().flex().flex_col().font_family(theme.ui_font.clone()).text_size(px(theme.ui_size)).child(body)
    }
}
