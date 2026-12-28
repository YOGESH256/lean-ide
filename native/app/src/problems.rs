//! The Problems block: every problem the language servers found, in one list.
//!
//! It listens to the servers from the moment the window is there, also while it is not on
//! screen: a server says each thing only once. What is on the list and how it is counted is
//! worked out in the `lsp` crate; this file draws it.

use crate::blocks::{BlockView, StatusItem, Tone};
use crate::editor_area::EditorArea;
use crate::hub::{self, Note};
use crate::language::{Language, LanguageEvent};
use crate::outline::hint;
use crate::paths::display_name;
use crate::theme::Theme;
use gpui::{AnyElement, App, Context, Entity, Subscription, UniformListScrollHandle, Window, div, prelude::*, px, uniform_list};
use lsp::{ProblemRow, Problems, Severity};
use std::ops::Range;
use std::path::{Path, PathBuf};

pub struct ProblemsArea {
    problems: Problems,
    /// The list as it is drawn, and the counts in words. Made from `problems` when those
    /// change, not for every frame.
    rows: Vec<ProblemRow>,
    summary: Option<String>,
    /// The list is about to be made anew. A server can report on hundreds of files at once;
    /// the list is made once after all of them, not once for each.
    remaking: bool,
    /// The project folder: folders are shown as seen from there.
    root: PathBuf,
    scroll: UniformListScrollHandle,
    _subscription: Option<Subscription>,
}

impl ProblemsArea {
    pub fn new(editor: Entity<EditorArea>, cx: &mut Context<Self>) -> Self {
        let language = editor.read(cx).language().cloned();
        let root = language.as_ref().map(|language| language.read(cx).root().to_path_buf()).unwrap_or_default();
        let subscription = language.map(|language| cx.subscribe(&language, Self::on_language_event));
        Self { problems: Problems::default(), rows: Vec::new(), summary: None, remaking: false, root, scroll: UniformListScrollHandle::new(), _subscription: subscription }
    }

    fn on_language_event(&mut self, language: Entity<Language>, event: &LanguageEvent, cx: &mut Context<Self>) {
        match event {
            LanguageEvent::Diagnostics { path, items } => self.problems.report(path.clone(), items.clone()),
            LanguageEvent::Stopped { .. } => {
                let language = language.read(cx);
                self.problems.retain(|path| language.has_helper(path));
            }
            LanguageEvent::Outline { .. } | LanguageEvent::Help { .. } | LanguageEvent::Suggestions { .. } | LanguageEvent::Definition { .. } => return,
        }
        if std::mem::replace(&mut self.remaking, true) {
            return;
        }
        // Runs once everything that has arrived by now is taken in.
        cx.spawn(async move |area, cx| {
            let _ = area.update(cx, |area, cx| {
                area.remaking = false;
                area.rows = area.problems.rows();
                area.summary = area.problems.summary();
                cx.notify();
            });
        })
        .detach();
    }

    /// The folder of a file as seen from the project's folder; nothing for a file right in it.
    fn folder(&self, path: &Path) -> String {
        let path = path.strip_prefix(&self.root).unwrap_or(path);
        path.parent().map(|folder| folder.to_string_lossy().into_owned()).unwrap_or_default()
    }

    fn draw_row(&self, ix: usize, theme: &Theme, cx: &mut Context<Self>) -> Option<AnyElement> {
        let line = div().w_full().h(px(theme.row_height)).flex().items_center().gap(px(theme.space(2.))).px(px(theme.space(3.)));
        Some(match self.rows.get(ix)? {
            ProblemRow::File { path, count } => line
                .child(div().min_w_0().truncate().text_color(theme.ink).child(display_name(path)))
                .child(div().min_w_0().truncate().text_color(theme.ink_3).child(self.folder(path)))
                .child(div().flex_none().text_color(theme.ink_3).child(count.to_string()))
                .into_any_element(),
            ProblemRow::Problem { line: number, message, severity, .. } => {
                let colour = match severity {
                    Severity::Error => theme.err,
                    Severity::Warning => theme.warn,
                    Severity::Info | Severity::Hint => theme.ink_3,
                };
                line.id(("problems-row", ix))
                    .pl(px(theme.space(6.)))
                    .text_color(theme.ink_2)
                    .hover(|style| style.bg(theme.hover))
                    .on_click(cx.listener(move |area, _, _, cx| area.open(ix, cx)))
                    .child(div().flex_none().size(px(theme.space(1.5))).rounded_full().bg(colour))
                    // Wide enough for four digits, so that the messages line up.
                    .child(div().flex_none().min_w(px(theme.space(8.))).text_color(theme.ink_3).child(number.to_string()))
                    .child(div().flex_1().min_w_0().truncate().child(message.clone()))
                    .into_any_element()
            }
        })
    }

    /// A click on a problem opens its file at its line.
    fn open(&mut self, ix: usize, cx: &mut Context<Self>) {
        if let Some(ProblemRow::Problem { path, line, .. }) = self.rows.get(ix) {
            hub::post(Note::OpenFile(path.clone(), Some(*line)), cx);
        }
    }
}

impl BlockView for ProblemsArea {
    /// The counts, as strongly as the worst problem deserves. Nothing when all is well.
    fn status(&self, _cx: &App) -> Vec<StatusItem> {
        let Some(summary) = &self.summary else { return Vec::new() };
        let tone = if self.problems.count(Severity::Error) > 0 {
            Tone::Error
        } else if self.problems.count(Severity::Warning) > 0 {
            Tone::Warn
        } else {
            Tone::Quiet
        };
        vec![StatusItem { text: summary.clone(), tone, grow: false }]
    }
}

impl Render for ProblemsArea {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.global::<Theme>().clone();
        let body = if self.rows.is_empty() {
            hint("No problems", &theme)
        } else {
            // Only the rows in view are built: a thousand problems cost no more than twenty.
            let rows = cx.processor(|area: &mut Self, range: Range<usize>, _window, cx| {
                let theme = cx.global::<Theme>().clone();
                range.filter_map(|ix| area.draw_row(ix, &theme, cx)).collect::<Vec<_>>()
            });
            uniform_list("problems-rows", self.rows.len(), rows).track_scroll(&self.scroll).flex_1().min_h_0().into_any_element()
        };
        // No background of its own: the template may want to show something through the block.
        div().size_full().flex().flex_col().font_family(theme.ui_font.clone()).text_size(px(theme.ui_size)).child(body)
    }
}
