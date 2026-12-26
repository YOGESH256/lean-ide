//! Blocks in windows of their own.
//!
//! Any block that is on screen can be pulled out of the main window ("floated"): it leaves the
//! arrangement and gets a window of its own, which can be moved, resized and put on another
//! display. Closing that window puts the block back. Which blocks float, and where their
//! windows are, is part of the template (its `floating` list), so they are back the next time.
//!
//! A block is in one place only: in the main window, in a window of its own, or not shown.
//! `Shell::place_block` is the one way from one place to another. The Blocks menu, the mark
//! next to a block's name and the floating window's own "put back" mark all go through it.
//!
//! The windows follow the template, never the other way round. Whatever changes the template
//! (a choice from the menu, an edit to its file, another template) ends with
//! `Shell::sync_floats`, which opens the windows that are missing and closes those that are
//! one too many. That is why no window can outlive the shell or the template it belongs to.

use crate::blocks::{Block, Command};
use crate::shell::{Shell, put_in};
use crate::backdrop;
use crate::theme::Theme;
use config::Floating;
use dock::{Limits, Rect};
use gpui::{
    AnyView, AnyWindowHandle, App, Bounds, Context, FocusHandle, MouseButton, Pixels, PlatformDisplay, SharedString, Subscription, Task, TitlebarOptions, WeakEntity, WeakFocusHandle,
    Window, WindowBackgroundAppearance, WindowBounds, WindowHandle, WindowOptions, canvas, div, point, prelude::*, px, size,
};
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::time::Duration;

/// Where a block is. It is in exactly one of these places.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place {
    /// In the main window, where the arrangement puts it.
    Main,
    /// In a window of its own.
    Floating,
    /// Nowhere: the block exists but is not shown.
    Hidden,
}

/// A window that is being moved reports its place many times a second. The template is
/// written once the window has been still for this long.
const SAVE_AFTER: Duration = Duration::from_millis(400);

/// One floating window of a shell.
struct Float {
    /// Tells this window apart from an earlier one for the same block that is still on its
    /// way to the screen.
    nr: usize,
    /// The block in it.
    id: String,
    /// The window. Opening one takes a moment: None until it is there.
    window: Option<AnyWindowHandle>,
    /// Where the template had the window when it was opened or last moved. A template that
    /// says something else later (its file was edited, another template was chosen) is how
    /// the shell knows that the window has to go where the template says.
    place: Option<Rect>,
    /// Where the window really is, as far as the shell knows. Not the same as `place` for a
    /// window the template gave no place, or one that had to be brought back onto a display.
    at: Rect,
    /// The display it is on, by the name the system knows it by; None while that is not known.
    display: Option<String>,
}

/// The floating windows of one shell, and what the shell needs to remember for them.
#[derive(Default)]
pub struct Floats {
    open: Vec<Float>,
    /// How many windows this shell has asked for so far.
    asked: usize,
    /// Where each block of the main window was drawn last, in that window: its whole group,
    /// header strip and all. A block that is pulled out gets a window exactly there.
    drawn: Rc<RefCell<HashMap<String, Bounds<Pixels>>>>,
    /// A window was moved and the template file does not know yet.
    places_unsaved: bool,
    /// Writes the template once the windows have been still for a moment.
    save: Option<Task<()>>,
    /// What had the keyboard in the main window when it was last drawn.
    keyboard: Keyboard,
}

impl Floats {
    /// Whether one of the windows that blocks have of their own is the window being worked
    /// in right now.
    pub fn any_active(&self, cx: &mut App) -> bool {
        self.open.iter().filter_map(|float| float.window).any(|window| window.update(cx, |_, window, _| window.is_window_active()).unwrap_or(false))
    }

    fn window_of(&self, id: &str) -> Option<AnyWindowHandle> {
        self.open.iter().find(|float| float.id == id).and_then(|float| float.window)
    }

    /// Offers a command to a block in the window the block is in. A floating block takes it
    /// inside its own window, so that what it opens, asks or gives the keyboard to is there
    /// and not in the main window. Returns whether the block took the command.
    pub(crate) fn offer(&self, block: &Rc<dyn Block>, command: Command, window: &mut Window, cx: &mut App) -> bool {
        let inside = self.window_of(block.id()).and_then(|float| float.update(cx, |_, window, cx| block.command(command.clone(), window, cx)).ok());
        // A floating window that cannot be reached (it is still on its way to the screen) must
        // not cost the command.
        inside.unwrap_or_else(|| block.command(command, window, cx))
    }

    /// A floating block has something new to show. Its window is left alone while any part
    /// of it can be seen: bringing a window to the front also gives it the keyboard, and that
    /// would take the keyboard away from where the user is typing every time a program is
    /// run. A window that cannot be seen at all (minimised, or wholly covered) is brought to
    /// the front. Returns whether the block has a floating window.
    pub(crate) fn reveal(&self, id: &str, cx: &mut App) -> bool {
        let Some(float) = self.open.iter().find(|float| float.id == id) else { return false };
        if let Some(window) = float.window {
            let _ = window.update(cx, |_, window, _| {
                if !window.is_visible() {
                    window.activate_window();
                }
            });
        }
        true
    }

    /// Brings a block's floating window to the front and gives it the keyboard.
    fn bring_to_front(&self, id: &str, cx: &mut App) {
        if let Some(window) = self.window_of(id) {
            let _ = window.update(cx, |_, window, _| window.activate_window());
        }
    }

    /// Something to lay over a group of the main window while it is drawn. It draws nothing:
    /// it notes where the group is, for each block in it.
    pub(crate) fn measure(&self, ids: &[String]) -> impl IntoElement + use<> {
        let (drawn, ids) = (self.drawn.clone(), ids.to_vec());
        canvas(
            move |bounds, _, _| {
                let mut drawn = drawn.borrow_mut();
                for id in ids {
                    drawn.insert(id, bounds);
                }
            },
            |_, _, _, _| {},
        )
        .absolute()
        .inset_0()
        .size_full()
    }

    /// Called whenever the main window is drawn: see `Keyboard`. With no floating window there
    /// is no other window the keyboard could be in.
    pub(crate) fn keyboard_follows(&mut self, window: &mut Window, cx: &App) {
        let other_windows = !self.open.is_empty();
        // Taking the keyboard brings a window to the front. The main window is large: brought
        // forward it would hide the floating window the person is working in, whenever that
        // one lies over it (a block that was just pulled out lies exactly where it was). So
        // from such a window the main window does not take the keyboard by itself. What was
        // asked for (a file opened from a floating file tree) is done and can be seen beside
        // the floating window; a click into the main window brings it forward as always.
        let in_front = cx.active_window();
        let here = window.display(cx).and_then(|display| name_of(&display));
        let would_hide = self.open.iter().any(|float| {
            float.window.is_some() && float.window == in_front && float.at.overlaps(&rect_of(window.bounds())) && (float.display.is_none() || here.is_none() || float.display == here)
        });
        self.keyboard.follow(other_windows, would_hide, window, cx);
    }
}

/// Keeps the keyboard with the block that asked for it, across windows.
///
/// Inside one window a block takes the keyboard by itself: the editor does when a file is
/// opened in it. With several windows that is not enough. The window that has the keyboard is
/// another one, so the typing would go nowhere: a click on a file in the main window opens it
/// in the floating editor, and the next key has to land there.
///
/// So each window looks, whenever it is drawn, at what has the keyboard inside it. When that
/// has changed while another window has the keyboard, this window takes it.
#[derive(Default)]
struct Keyboard {
    /// What had the keyboard inside the window at the last look; the outer None before the
    /// first look. Held loosely: remembering what had the keyboard must not keep it alive
    /// (a tab that was closed since).
    seen: Option<Option<WeakFocusHandle>>,
}

impl Keyboard {
    /// `would_hide`: coming to the front, this window would lie over the window the person is
    /// working in.
    fn follow(&mut self, other_windows: bool, would_hide: bool, window: &mut Window, cx: &App) {
        let now = window.focused(cx).map(|focused| focused.downgrade());
        let before = self.seen.replace(now.clone());
        if takes_keyboard(before.as_ref(), &now, window.is_window_active(), other_windows) && !would_hide {
            window.activate_window();
        }
    }
}

/// Whether a window should take the keyboard from another window of the app: something
/// inside it was given the keyboard since the last look, and the window does not have it.
/// The first look only notes what is there: a window that just opened takes nothing.
fn takes_keyboard<T: PartialEq>(before: Option<&Option<T>>, now: &Option<T>, has_keyboard: bool, other_windows: bool) -> bool {
    other_windows && !has_keyboard && now.is_some() && before.is_some_and(|before| before != now)
}

/// Why a block may not go from one place to another; None when it may.
///
/// The main window always keeps one block, however many float: it is the window that carries
/// the bars and whose closing ends the app, and with nothing in it there would be nothing to
/// get back to. A block that still needs Save or Stop is not taken off the screen, from the
/// main window or from a floating one: off the screen those commands could not reach it.
/// Moving between the main window and a floating one loses nothing, so only the first rule
/// applies there, and putting a block back is never refused.
fn refusal(title: &str, from: Place, to: Place, in_main_window: usize, unsaved: bool, running: bool) -> Option<String> {
    if from == Place::Main && in_main_window <= 1 {
        Some(format!("{title} is the only block in the main window: it stays"))
    } else if to == Place::Hidden && unsaved {
        Some(format!("Save or close what is unsaved in {title} before taking it off the screen"))
    } else if to == Place::Hidden && running {
        Some(format!("Stop the program in {title} (Cmd+.) before taking it off the screen"))
    } else {
        None
    }
}

impl Shell {
    /// Where a block is now.
    pub(crate) fn place_of(&self, id: &str) -> Place {
        if self.template.floats(id) {
            Place::Floating
        } else if self.template.layout.contains(id) {
            Place::Main
        } else {
            Place::Hidden
        }
    }

    fn blocks_in_main_window(&self) -> usize {
        self.blocks.iter().filter(|block| self.template.layout.contains(block.id())).count()
    }

    /// Moves a block to one of its three places: into the main window, into a window of its
    /// own, or off the screen. The Blocks menu and the marks in the windows all end here. The
    /// template is saved.
    pub fn place_block(&mut self, id: &str, to: Place, window: &mut Window, cx: &mut Context<Self>) {
        // As with a drag: read an edit to the file first, then change and save.
        self.reload_template_if_changed(window, cx);
        let Some(block) = self.block(id).cloned() else { return };
        let from = self.place_of(id);
        if from == to {
            // Asked to float what floats already: the least to do is to show where it is.
            if to == Place::Floating {
                self.floats.bring_to_front(id, cx);
            }
            return;
        }
        if let Some(refusal) = refusal(block.title(), from, to, self.blocks_in_main_window(), block.has_unsaved(cx), block.is_running(cx)) {
            self.show(refusal, true, cx);
            return;
        }
        match (from, to) {
            (Place::Main, _) => {
                // The arrangement just before and just after is remembered: when the block
                // comes back and nothing else has changed, it gets its old place exactly.
                let before = self.template.layout.clone();
                if to == Place::Floating {
                    let (place, display) = self.lifted_place(id, window, cx);
                    self.template.float(id, place, display);
                } else {
                    self.template.layout.remove(id);
                }
                self.before_hiding.insert(id.to_string(), (before, self.template.layout.clone()));
            }
            (_, Place::Main) => {
                self.template.unfloat(id);
                // Back to exactly where it was, when nothing else was moved meanwhile; else to
                // where such a block belongs.
                match self.before_hiding.remove(id) {
                    Some((before, after)) if after == self.template.layout => self.template.layout = before,
                    _ => put_in(&mut self.template.layout, block.as_ref()),
                }
                self.template.layout.show(id);
                block.wake(cx);
                if from == Place::Floating {
                    // The user was working in the block when its window went: the keyboard
                    // goes back into the main window with it.
                    block.focus(window, cx);
                    window.activate_window();
                }
            }
            (Place::Floating, _) => {
                self.template.unfloat(id);
            }
            (Place::Hidden, _) => {
                self.template.float(id, None, None);
                block.wake(cx);
            }
        }
        self.sync_floats(true, window, cx);
        self.save_template(cx);
        self.set_menus(cx);
        cx.notify();
    }

    /// Where the window goes for a block that is pulled out of the main window: exactly where
    /// its group is drawn there, so that the block looks lifted off, not sent away. Nothing
    /// when the block was never drawn; the window then opens over the middle of the main one.
    fn lifted_place(&self, id: &str, window: &Window, cx: &App) -> (Option<Rect>, Option<String>) {
        let Some(group) = self.floats.drawn.borrow().get(id).copied() else { return (None, None) };
        let frame = window.bounds();
        let place = rect_of(Bounds { origin: frame.origin + group.origin, size: group.size });
        (Some(place), window.display(cx).and_then(|display| name_of(&display)))
    }

    /// Opens and closes floating windows until they are what the template says: one for each
    /// block in its `floating` list that exists here, at the place the list gives. A window
    /// opened because the user just asked for it takes the keyboard (`with_keyboard`); one
    /// that is only being brought back, at the start or with a template, leaves the keyboard
    /// where it is.
    pub(crate) fn sync_floats(&mut self, with_keyboard: bool, window: &mut Window, cx: &mut Context<Self>) {
        let wanted: Vec<Floating> = self.template.floating.iter().filter(|entry| self.block(&entry.block).is_some()).cloned().collect();
        let (stay, go): (Vec<Float>, Vec<Float>) = std::mem::take(&mut self.floats.open).into_iter().partition(|float| {
            // A template that names no place is content with wherever the window is.
            wanted.iter().any(|entry| entry.block == float.id && (entry.place.is_none() || entry.place == float.place))
        });
        self.floats.open = stay;
        for float in go {
            if let Some(window) = float.window {
                close(window, cx);
            }
        }
        for entry in wanted {
            if !self.floats.open.iter().any(|float| float.id == entry.block) {
                self.open_float(&entry, with_keyboard, window, cx);
            }
        }
    }

    /// Another template is in use now (its file was edited, or another one was chosen): its
    /// floating list decides which windows there are.
    pub(crate) fn floats_follow_template(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // What was noted about the windows of the template before is not for this one.
        self.floats.places_unsaved = false;
        self.floats.save = None;
        self.sync_floats(false, window, cx);
    }

    /// Opens the window for one entry of the template's floating list.
    fn open_float(&mut self, entry: &Floating, with_keyboard: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(block) = self.block(&entry.block).cloned() else { return };
        let Some(main) = window.window_handle().downcast::<Shell>() else { return };
        let theme = cx.global::<Theme>();
        // Never narrower than a file tree or lower than four bars; and within reach as long
        // as the part of its bar beside the traffic lights is on a display.
        let limits = Limits { least: (theme.sidebar_width, theme.bar_height * 4.0), hold: (theme.traffic_width, theme.row_height) };
        let (step, glass) = (theme.row_height, theme.glass);

        // The remembered place, checked against the displays that are there now. A window
        // without one opens over the middle of the main window, on the same display.
        let displays = cx.displays();
        let known: Vec<dock::Display> = displays.iter().map(|display| dock::Display { name: name_of(display).unwrap_or_default(), area: rect_of(display.visible_bounds()) }).collect();
        let (wanted, on) = match entry.place {
            Some(place) => (place, entry.display.clone()),
            None => {
                let taken: Vec<Rect> = self.floats.open.iter().map(|float| float.at).collect();
                (dock::first_place(rect_of(window.bounds()), &taken, step), window.display(cx).and_then(|display| name_of(&display)))
            }
        };
        let (display_id, at) = match dock::settle(wanted, on.as_deref(), &known, limits) {
            Some((index, at)) => (Some(displays[index].id()), at),
            None => (None, wanted),
        };
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds { origin: point(px(at.x), px(at.y)), size: size(px(at.width), px(at.height)) })),
            display_id,
            // As in the main window: no title bar from the system. The window's own slim bar
            // is drawn under the traffic lights, which stay where the system puts them.
            titlebar: Some(TitlebarOptions { title: Some(block.title().to_string().into()), appears_transparent: true, traffic_light_position: None }),
            focus: with_keyboard,
            window_background: background(glass),
            window_min_size: Some(size(px(limits.least.0), px(limits.least.1))),
            ..Default::default()
        };

        self.floats.asked += 1;
        let nr = self.floats.asked;
        self.floats.open.push(Float { nr, id: entry.block.clone(), window: None, place: entry.place, at, display: on.clone() });
        let shell = cx.weak_entity();
        let opening = cx.open_window(options, move |window, cx| cx.new(|cx| FloatWindow::new(block, shell, main, window, cx)));
        cx.spawn(async move |shell, cx| {
            let opened = opening.await.map(AnyWindowHandle::from).map_err(|err| err.to_string());
            let expected = shell.update(cx, |shell, cx| shell.float_opened(nr, &opened, cx)).unwrap_or(false);
            // Nobody waits for the window any more: the shell is gone, or the block went
            // somewhere else while the window was on its way.
            if !expected && let Ok(window) = opened {
                cx.update(|cx| close(window, cx));
            }
        })
        .detach();
    }

    /// A window that was asked for is there, or could not be opened. Returns false when the
    /// shell no longer expects it.
    fn float_opened(&mut self, nr: usize, opened: &Result<AnyWindowHandle, String>, cx: &mut Context<Self>) -> bool {
        let Some(index) = self.floats.open.iter().position(|float| float.nr == nr) else { return false };
        match opened {
            Ok(window) => self.floats.open[index].window = Some(*window),
            Err(err) => {
                // Without a window the block would be on no screen at all: it goes back into
                // the main window. The template file is left alone, so that a window that
                // could not be opened this once (the app is about to quit) is tried again
                // the next time.
                let id = self.floats.open.remove(index).id;
                self.template.unfloat(&id);
                if let Some(block) = self.block(&id).cloned() {
                    put_in(&mut self.template.layout, block.as_ref());
                    self.show(format!("Could not open a window for {}: {err}", block.title()), true, cx);
                }
                self.set_menus(cx);
            }
        }
        true
    }

    /// A floating window is closing by itself (its red button, or its "put back" mark): the
    /// block in it goes back into the main window.
    fn float_closing(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        // The window is forgotten first: it is on its way out and must not be closed twice.
        self.floats.open.retain(|float| float.id != id);
        self.place_block(id, Place::Main, window, cx);
    }

    /// A floating window was moved or resized: the template notes where it is now, and is
    /// written once the window has been still for a moment.
    fn float_moved(&mut self, id: &str, place: Rect, display: Option<String>, cx: &mut Context<Self>) {
        // A window that is on its way out has nothing to say any more.
        let Some(float) = self.floats.open.iter_mut().find(|float| float.id == id) else { return };
        float.at = place;
        float.display = display.clone();
        if !self.template.set_place(id, place, display) {
            return;
        }
        float.place = Some(place);
        self.floats.places_unsaved = true;
        self.floats.save = Some(cx.spawn(async move |shell, cx| {
            cx.background_executor().timer(SAVE_AFTER).await;
            let _ = shell.update(cx, |shell, cx| shell.save_float_places(cx));
        }));
    }

    /// Writes the template now if a floating window was moved since it was last written.
    /// Called before anything that would lose the note: quitting, another template.
    pub(crate) fn save_float_places(&mut self, cx: &mut Context<Self>) {
        if std::mem::take(&mut self.floats.places_unsaved) {
            self.save_template(cx);
        }
    }

    /// Closes every floating window without putting its block anywhere, and without a word in
    /// the template: for when the shell itself goes away (another kit takes the window). The
    /// template keeps its floating list, so the windows are back when the template is.
    pub(crate) fn close_floats(&mut self, cx: &mut App) {
        self.floats.save = None;
        for float in std::mem::take(&mut self.floats.open) {
            if let Some(window) = float.window {
                close(window, cx);
            }
        }
    }

    /// The small mark next to a block's name in the main window that pulls the block out into
    /// a window of its own. It shows while the pointer is over the name (`group` is the name's
    /// hover group). None for the only block of the main window, which cannot be pulled out.
    pub(crate) fn float_mark(&self, id: &str, group: SharedString, theme: &Theme, cx: &Context<Self>) -> Option<impl IntoElement + use<>> {
        if self.blocks_in_main_window() <= 1 {
            return None;
        }
        let block = id.to_string();
        Some(
            div()
                .id(SharedString::from(format!("float-{id}")))
                .flex_none()
                .size(px(theme.space(4.)))
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(theme.control_radius))
                .text_color(theme.ink_3)
                .hover(|s| s.bg(theme.active).text_color(theme.ink))
                .opacity(0.)
                .group_hover(group, |s| s.opacity(1.))
                .tooltip(hint("Float in a window of its own"))
                // A press on the mark is not the start of dragging the block by its name.
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_click(cx.listener(move |shell, _, window, cx| {
                    cx.stop_propagation();
                    shell.place_block(&block, Place::Floating, window, cx);
                }))
                .child("↗"),
        )
    }
}

/// Closes a floating window for good, without putting its block anywhere.
fn close(window: AnyWindowHandle, cx: &mut App) {
    let shut = move |cx: &mut App| window.update(cx, |_, window, _| window.remove_window()).is_ok();
    // A window that is in the middle of something cannot be reached now: once that is over.
    // (When it cannot be reached because it is gone already, the second try changes nothing.)
    if !shut(cx) {
        cx.defer(move |cx| {
            shut(cx);
        });
    }
}

/// Runs `f` on the shell a floating window belongs to, in the main window, once whatever is
/// going on right now is over. A floating window is in the middle of its own work whenever it
/// has something to say; the shell may want to close that very window in answer, and a window
/// cannot be closed from inside its own work.
fn tell_shell(main: WindowHandle<Shell>, shell: &WeakEntity<Shell>, cx: &mut App, f: impl FnOnce(&mut Shell, &mut Window, &mut Context<Shell>) + 'static) {
    let shell = shell.clone();
    cx.defer(move |cx| {
        let _ = main.update(cx, |root, window, cx| {
            // The main window may belong to another shell by now (another kit was chosen):
            // that one knows nothing of this floating window.
            if cx.entity_id() == shell.entity_id() {
                f(root, window, cx);
            }
        });
    });
}

fn background(glass: bool) -> WindowBackgroundAppearance {
    if glass { WindowBackgroundAppearance::Blurred } else { WindowBackgroundAppearance::Opaque }
}

/// A window's or a display's rectangle in whole numbers, as the template keeps it.
fn rect_of(bounds: Bounds<Pixels>) -> Rect {
    Rect::new(f32::from(bounds.origin.x).round(), f32::from(bounds.origin.y).round(), f32::from(bounds.size.width).round(), f32::from(bounds.size.height).round())
}

/// The name the system knows a display by. It stays the same when the display is unplugged
/// and plugged in again, which the display's number does not.
fn name_of(display: &Rc<dyn PlatformDisplay>) -> Option<String> {
    display.uuid().ok().map(|name| name.to_string())
}

/// What a floating window shows: a slim bar with the block's name and the mark that puts the
/// block back, and under it the block, alone.
pub struct FloatWindow {
    block: Rc<dyn Block>,
    /// The shell the block belongs to, and that shell's window.
    shell: WeakEntity<Shell>,
    main: WindowHandle<Shell>,
    /// Holds the keyboard when the block does not want it.
    focus: FocusHandle,
    keyboard: Keyboard,
    _subscriptions: Vec<Subscription>,
}

impl FloatWindow {
    fn new(block: Rc<dyn Block>, shell: WeakEntity<Shell>, main: WindowHandle<Shell>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let this = cx.weak_entity();
        let subscriptions = vec![
            // Where the window is goes into the template.
            cx.observe_window_bounds(window, |this, window, cx| this.report_place(window, cx)),
            // Which display it is on is told separately, and not always before the move.
            window.observe_window_display(move |window, cx| {
                let _ = this.update(cx, |this, cx| this.report_place(window, cx));
            }),
            // The look is the same in every window of the app. Glass is a property of each
            // window, so each one has to turn it on and off for itself.
            cx.observe_global_in::<Theme>(window, |_, window, cx| {
                window.set_background_appearance(background(cx.global::<Theme>().glass));
                cx.notify();
            }),
            // Coming back to this window: what the block shows of the world outside may be
            // out of date.
            cx.observe_window_activation(window, |this, window, cx| {
                if window.is_window_active() {
                    this.block.came_back(cx);
                }
            }),
        ];
        // The red button puts the block back into the main window. The window itself may
        // close at once: the block is not lost with it, the shell still holds it.
        let (id, main_window, of_shell) = (block.id().to_string(), main, shell.clone());
        window.on_window_should_close(cx, move |_, cx| {
            let id = id.clone();
            tell_shell(main_window, &of_shell, cx, move |shell, window, cx| shell.float_closing(&id, window, cx));
            true
        });
        // The block is alone here, so whatever is typed in this window is for the block.
        block.focus(window, cx);
        let mut keyboard = Keyboard::default();
        // A floating window is small and is where the person looks next: it may come forward.
        keyboard.follow(true, false, window, cx);
        Self { block, shell, main, focus: cx.focus_handle(), keyboard, _subscriptions: subscriptions }
    }

    /// Tells the shell where the window is now.
    fn report_place(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // For a window that fills the screen, what counts is where it goes back to afterwards.
        let place = rect_of(window.window_bounds().get_bounds());
        let display = window.display(cx).and_then(|display| name_of(&display));
        let id = self.block.id().to_string();
        tell_shell(self.main, &self.shell, cx, move |shell, _, cx| shell.float_moved(&id, place, display, cx));
    }
}

impl Render for FloatWindow {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.keyboard.follow(true, false, window, cx);
        let theme = cx.global::<Theme>();

        let (id, main, shell) = (self.block.id().to_string(), self.main, self.shell.clone());
        let put_back = div()
            .id("put-back")
            .flex_none()
            .h(px(theme.space(5.)))
            .px(px(theme.space(2.)))
            .flex()
            .items_center()
            .rounded(px(theme.control_radius))
            .text_color(theme.ink_3)
            .hover(|s| s.bg(theme.active).text_color(theme.ink))
            .tooltip(hint("Put back into the main window"))
            .on_click(move |_, window, cx| {
                let id = id.clone();
                tell_shell(main, &shell, cx, move |shell, window, cx| shell.float_closing(&id, window, cx));
                window.remove_window();
            })
            .child("↙ Put back");
        // The bar is as slim as the strip a block has above it in the main window. Room is
        // kept on its left for the traffic lights, as in the main window's title bar.
        let bar = div()
            .h(px(theme.row_height))
            .flex_none()
            .flex()
            .items_center()
            .gap(px(theme.space(2.)))
            .pl(px(theme.traffic_width))
            .pr(px(theme.space(1.)))
            .bg(theme.bar)
            .border_b_1()
            .border_color(theme.line)
            .font_family(theme.ui_font.clone())
            .text_size(px(theme.ui_size - 1.))
            .child(div().flex_1().min_w_0().truncate().text_color(theme.ink_2).child(self.block.title().to_string()))
            .child(put_back);

        // The same layers as the main window: the window's own colour first, on it what the
        // template puts behind the blocks, then the bar and the block on its coat, and last
        // what the template puts in front of everything. The window itself is the piece the
        // block lies on, so there is no room around it and no round corner.
        div()
            .size_full()
            .relative()
            .flex()
            .flex_col()
            .bg(theme.window)
            .children(backdrop::behind(theme, backdrop::seconds(cx)))
            .track_focus(&self.focus)
            .child(bar)
            // A picture of the block's own lies under it, as in the main window.
            .child(div().flex_1().min_h_0().relative().bg(theme.surface).children(backdrop::block_picture(theme, self.block.id(), 0.0)).child(self.block.view()))
            .children(backdrop::in_front(theme, backdrop::seconds(cx), None))
    }
}

/// A few words that appear next to the pointer when it rests on a mark.
struct Hint(&'static str);

impl Render for Hint {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.global::<Theme>();
        div()
            .px(px(theme.space(2.)))
            .py(px(theme.space(1.)))
            .rounded(px(theme.space(1.5)))
            .bg(theme.raised)
            .border_1()
            .border_color(theme.line)
            .font_family(theme.ui_font.clone())
            .text_size(px(theme.ui_size - 1.))
            .text_color(theme.ink_2)
            .child(self.0)
    }
}

/// Makes the words for a mark, in the form the toolkit asks for.
fn hint(text: &'static str) -> impl Fn(&mut Window, &mut App) -> AnyView {
    move |_, cx| cx.new(|_| Hint(text)).into()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The refusal for a block called Output, in a main window with `in_main_window` blocks.
    fn refused(from: Place, to: Place, in_main_window: usize, unsaved: bool, running: bool) -> Option<String> {
        refusal("Output", from, to, in_main_window, unsaved, running)
    }

    #[test]
    fn the_last_block_of_the_main_window_can_neither_be_hidden_nor_floated() {
        for to in [Place::Hidden, Place::Floating] {
            assert_eq!(refused(Place::Main, to, 1, false, false).as_deref(), Some("Output is the only block in the main window: it stays"));
            assert_eq!(refused(Place::Main, to, 2, false, false), None);
        }
        // However many blocks float does not count: what is asked is what the main window has
        // left. A floating block is not in it, so it can always go.
        assert_eq!(refused(Place::Floating, Place::Hidden, 1, false, false), None);
    }

    #[test]
    fn a_block_that_still_needs_save_or_stop_is_not_taken_off_the_screen() {
        for from in [Place::Main, Place::Floating] {
            assert_eq!(refused(from, Place::Hidden, 3, true, false).as_deref(), Some("Save or close what is unsaved in Output before taking it off the screen"));
            assert_eq!(refused(from, Place::Hidden, 3, false, true).as_deref(), Some("Stop the program in Output (Cmd+.) before taking it off the screen"));
        }
    }

    #[test]
    fn a_block_keeps_its_work_when_it_moves_between_the_windows() {
        // In a floating window Save and Stop still reach it, so nothing stands in the way.
        assert_eq!(refused(Place::Main, Place::Floating, 2, true, true), None);
        assert_eq!(refused(Place::Hidden, Place::Floating, 1, false, false), None);
    }

    #[test]
    fn putting_a_block_back_is_never_refused() {
        for from in [Place::Floating, Place::Hidden] {
            for in_main_window in [0, 1, 5] {
                assert_eq!(refused(from, Place::Main, in_main_window, true, true), None);
            }
        }
    }

    #[test]
    fn a_window_takes_the_keyboard_when_something_in_it_was_given_the_keyboard() {
        // "editor" had the keyboard inside this window, now "new tab" has, and the window that
        // has the keyboard is another one.
        assert!(takes_keyboard(Some(&Some("editor")), &Some("new tab"), false, true));
        assert!(takes_keyboard(Some(&None), &Some("new tab"), false, true));
    }

    #[test]
    fn a_window_leaves_the_keyboard_alone_when_nothing_in_it_asked_for_it() {
        // Nothing changed inside (a program was run from the other window, say).
        assert!(!takes_keyboard(Some(&Some("editor")), &Some("editor"), false, true));
        // The window has the keyboard already.
        assert!(!takes_keyboard(Some(&Some("editor")), &Some("new tab"), true, true));
        // Whatever had the keyboard inside is gone: nothing here wants it.
        assert!(!takes_keyboard(Some(&Some("editor")), &None, false, true));
        // The first look at a window that just opened.
        assert!(!takes_keyboard(None, &Some("editor"), false, true));
        // There is no other window the keyboard could be in.
        assert!(!takes_keyboard(Some(&Some("editor")), &Some("new tab"), false, false));
    }
}
