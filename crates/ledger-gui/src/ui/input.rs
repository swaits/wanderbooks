//! A single-line text field for GPUI, plain or masked (a passphrase).
//!
//! ```text
//! GOAL: one reusable field every GPUI page types into: native IME,
//!       selection, clipboard, pointer caret and drag, keyboard editing,
//!       change and submit events, an accessible role and label, keyboard
//!       focus that shows.
//! INVARIANTS:
//!   1. Offsets are UTF-8 byte offsets on char boundaries inside the field;
//!      the platform sees UTF-16 offsets, converted at the trait boundary.
//!   2. A masked field never hands its text to anything but `take_secret`:
//!      not to the clipboard (copy and cut do nothing), not to the platform
//!      (`text_for_range` answers with bullets), not to accessibility (no
//!      value), not to `Debug`, not to `text()`.
//!   3. Every buffer the field drops is zeroized first, masked or not.
//!   4. `TextFieldEvent::Changed` is emitted exactly when the text changes;
//!      selection moves alone emit nothing.
//! ```
//!
//! # Use
//!
//! Bind the keys once at start-up, make the field an entity, render it as a
//! child, and subscribe to its events. Colours come in as arguments, so the
//! field follows whatever theme the caller draws with; font family and size
//! are inherited from the parent's text style (set `InterTab tnum` there).
//!
//! ```ignore
//! use ledger_gui::ui::input::{TextField, TextFieldColors, TextFieldEvent, bind_keys};
//!
//! // Once, when the application starts.
//! bind_keys(cx);
//!
//! // In a view's constructor.
//! let colors = TextFieldColors {
//!     text: rgb(0x1f2328).into(),
//!     placeholder: rgb(0x8c959f).into(),
//!     background: rgb(0xffffff).into(),
//!     border: rgb(0xd0d7de).into(),
//!     border_focused: rgb(0x0969da).into(),
//!     selection: rgba(0x0969da40).into(),
//!     caret: rgb(0x0969da).into(),
//! };
//! let pass = cx.new(|cx| {
//!     TextField::new("Passphrase", colors, cx)
//!         .masked()
//!         .placeholder("At least 12 characters")
//! });
//! cx.subscribe(&pass, |this, field, event, cx| match event {
//!     TextFieldEvent::Changed => cx.notify(),
//!     TextFieldEvent::Submitted => {
//!         let secret = field.update(cx, |f, cx| f.take_secret(cx));
//!         this.unlock(secret, cx);
//!     }
//! })
//! .detach();
//!
//! // In render: it fills the width it is given (at least 120 px).
//! div().w(px(320.)).child(pass.clone())
//! ```

use std::ops::Range;

use gpui::{
    App, Bounds, ClipboardItem, Context, CursorStyle, ElementId, ElementInputHandler, Entity,
    EntityInputHandler, EventEmitter, FocusHandle, Focusable, GlobalElementId, Hsla, KeyBinding,
    LayoutId, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, PaintQuad, Pixels, Point,
    Role, ShapedLine, SharedString, Style, TextRun, UTF16Selection, UnderlineStyle, Window, div,
    fill, point, prelude::*, px, relative, size,
};
use zeroize::Zeroize;

use crate::owner::Secret;

/// The key context the field's bindings live in.
const KEY_CONTEXT: &str = "TextField";
/// What a masked field draws for each character.
const BULLET: char = '•';

mod actions {
    #![allow(missing_docs)]
    gpui::actions!(
        text_field,
        [
            Backspace,
            Delete,
            DeleteWordLeft,
            DeleteWordRight,
            Left,
            Right,
            WordLeft,
            WordRight,
            SelectLeft,
            SelectRight,
            SelectWordLeft,
            SelectWordRight,
            Home,
            End,
            SelectHome,
            SelectEnd,
            SelectAll,
            Copy,
            Cut,
            Paste,
            Submit,
            ShowCharacterPalette,
        ]
    );
}
use actions::*;

/// Word-wise backspace, delete, left, right, shift-left, shift-right.
fn word_keys() -> [&'static str; 6] {
    if cfg!(target_os = "macos") {
        [
            "alt-backspace",
            "alt-delete",
            "alt-left",
            "alt-right",
            "alt-shift-left",
            "alt-shift-right",
        ]
    } else {
        [
            "ctrl-backspace",
            "ctrl-delete",
            "ctrl-left",
            "ctrl-right",
            "ctrl-shift-left",
            "ctrl-shift-right",
        ]
    }
}

/// Select all, copy, cut, paste: Cmd on macOS, Ctrl elsewhere.
fn edit_keys() -> [&'static str; 4] {
    if cfg!(target_os = "macos") {
        ["cmd-a", "cmd-c", "cmd-x", "cmd-v"]
    } else {
        ["ctrl-a", "ctrl-c", "ctrl-x", "ctrl-v"]
    }
}

/// Registers the field's keyboard bindings. Call once when the app starts.
///
/// Editing keys use Cmd on macOS and Ctrl elsewhere; word moves are Alt on
/// macOS and Ctrl elsewhere, as each platform's own fields do.
pub fn bind_keys(cx: &mut App) {
    let c = Some(KEY_CONTEXT);
    let [wb, wd, wl, wr, wsl, wsr] = word_keys();
    let [all, copy, cut, paste] = edit_keys();
    let mut keys = vec![
        KeyBinding::new("backspace", Backspace, c),
        KeyBinding::new("shift-backspace", Backspace, c),
        KeyBinding::new("delete", Delete, c),
        KeyBinding::new(wb, DeleteWordLeft, c),
        KeyBinding::new(wd, DeleteWordRight, c),
        KeyBinding::new("left", Left, c),
        KeyBinding::new("right", Right, c),
        KeyBinding::new(wl, WordLeft, c),
        KeyBinding::new(wr, WordRight, c),
        KeyBinding::new("shift-left", SelectLeft, c),
        KeyBinding::new("shift-right", SelectRight, c),
        KeyBinding::new(wsl, SelectWordLeft, c),
        KeyBinding::new(wsr, SelectWordRight, c),
        KeyBinding::new("home", Home, c),
        KeyBinding::new("end", End, c),
        KeyBinding::new("up", Home, c),
        KeyBinding::new("down", End, c),
        KeyBinding::new("shift-home", SelectHome, c),
        KeyBinding::new("shift-end", SelectEnd, c),
        KeyBinding::new(all, SelectAll, c),
        KeyBinding::new(copy, Copy, c),
        KeyBinding::new(cut, Cut, c),
        KeyBinding::new(paste, Paste, c),
        KeyBinding::new("shift-insert", Paste, c),
        KeyBinding::new("ctrl-insert", Copy, c),
        KeyBinding::new("shift-delete", Cut, c),
        KeyBinding::new("enter", Submit, c),
    ];
    if cfg!(target_os = "macos") {
        keys.extend([
            KeyBinding::new("cmd-left", Home, c),
            KeyBinding::new("cmd-right", End, c),
            KeyBinding::new("cmd-shift-left", SelectHome, c),
            KeyBinding::new("cmd-shift-right", SelectEnd, c),
            KeyBinding::new("cmd-backspace", SelectHome, c),
            KeyBinding::new("ctrl-a", Home, c),
            KeyBinding::new("ctrl-e", End, c),
            KeyBinding::new("ctrl-cmd-space", ShowCharacterPalette, c),
        ]);
    }
    cx.bind_keys(keys);
}

/// The field's colours, from the caller's theme.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TextFieldColors {
    /// Typed text.
    pub text: Hsla,
    /// The placeholder, shown while the field is empty.
    pub placeholder: Hsla,
    /// The field's fill.
    pub background: Hsla,
    /// The border at rest.
    pub border: Hsla,
    /// The border and focus ring while the field has keyboard focus.
    pub border_focused: Hsla,
    /// The selection's fill (give it some transparency).
    pub selection: Hsla,
    /// The caret.
    pub caret: Hsla,
}

/// What a field tells its subscribers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TextFieldEvent {
    /// The text changed (typing, IME commit, paste, cut, delete, `set_text`).
    Changed,
    /// The person pressed Enter.
    Submitted,
}

/// A single-line text field. See the module docs for an example.
pub struct TextField {
    focus_handle: FocusHandle,
    label: SharedString,
    placeholder: SharedString,
    colors: TextFieldColors,
    masked: bool,
    content: String,
    /// UTF-8 byte range; empty is a caret.
    selected: Range<usize>,
    /// The caret is at `selected.start` (the selection grew leftward).
    reversed: bool,
    /// The IME's uncommitted composition, if any.
    marked: Option<Range<usize>>,
    /// Horizontal scroll, so the caret stays in view in a narrow field.
    scroll_x: Pixels,
    last_layout: Option<ShapedLine>,
    last_bounds: Option<Bounds<Pixels>>,
    dragging: bool,
}

impl std::fmt::Debug for TextField {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let mut d = f.debug_struct("TextField");
        d.field("label", &self.label).field("masked", &self.masked);
        if self.masked {
            d.field("content", &"…");
        } else {
            d.field("content", &self.content);
        }
        d.field("selected", &self.selected).finish()
    }
}

impl Drop for TextField {
    fn drop(&mut self) {
        self.content.zeroize();
    }
}

impl EventEmitter<TextFieldEvent> for TextField {}

impl Focusable for TextField {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl TextField {
    /// A plain, empty field. `label` is its accessible name.
    pub fn new(label: impl Into<SharedString>, colors: TextFieldColors, cx: &mut App) -> Self {
        Self {
            focus_handle: cx.focus_handle().tab_stop(true),
            label: label.into(),
            placeholder: SharedString::default(),
            colors,
            masked: false,
            content: String::new(),
            selected: 0..0,
            reversed: false,
            marked: None,
            scroll_x: px(0.),
            last_layout: None,
            last_bounds: None,
            dragging: false,
        }
    }

    /// Makes this a passphrase field: drawn as bullets, never copied, read
    /// only with [`TextField::take_secret`].
    pub fn masked(mut self) -> Self {
        self.masked = true;
        self
    }

    /// Text shown, dimmed, while the field is empty.
    pub fn placeholder(mut self, text: impl Into<SharedString>) -> Self {
        self.placeholder = text.into();
        self
    }

    /// Whether this is a passphrase field.
    pub fn is_masked(&self) -> bool {
        self.masked
    }

    /// Whether the field holds no text.
    pub fn is_empty(&self) -> bool {
        self.content.is_empty()
    }

    /// The text of a plain field. Always `""` for a masked field: read that
    /// with [`TextField::take_secret`].
    pub fn text(&self) -> &str {
        if self.masked { "" } else { &self.content }
    }

    /// How many characters the field holds: a length, never the text, so a
    /// masked field's rule (at least so many) can be checked.
    pub fn char_count(&self) -> usize {
        self.content.chars().count()
    }

    /// Whether this field holds the same text as `other` (a passphrase
    /// typed twice): an answer, never the text.
    pub fn same_text(&self, other: &TextField) -> bool {
        self.content == other.content
    }

    /// Moves the text out as a [`Secret`] and leaves the field empty.
    /// Works on a plain field too; emits `Changed` when it held text.
    pub fn take_secret(&mut self, cx: &mut Context<Self>) -> Secret {
        let secret = Secret(std::mem::take(&mut self.content));
        self.reset_selection();
        if !secret.0.is_empty() {
            cx.emit(TextFieldEvent::Changed);
        }
        cx.notify();
        secret
    }

    /// Replaces the text (caret at the end). Emits `Changed` when it differs.
    pub fn set_text(&mut self, text: &str, cx: &mut Context<Self>) {
        let len = self.content.len();
        self.marked = None;
        self.splice(0..len, text, cx);
    }

    /// Empties the field (zeroizing what it held).
    pub fn clear(&mut self, cx: &mut Context<Self>) {
        self.set_text("", cx);
    }

    /// New colours, when the theme changes.
    pub fn set_colors(&mut self, colors: TextFieldColors, cx: &mut Context<Self>) {
        self.colors = colors;
        cx.notify();
    }

    /// The selection as a UTF-8 byte range, and whether the caret is at its
    /// start.
    pub fn selection(&self) -> (Range<usize>, bool) {
        (self.selected.clone(), self.reversed)
    }

    fn reset_selection(&mut self) {
        self.selected = 0..0;
        self.reversed = false;
        self.marked = None;
        self.scroll_x = px(0.);
    }

    fn caret(&self) -> usize {
        if self.reversed {
            self.selected.start
        } else {
            self.selected.end
        }
    }

    /// The one place text changes: replaces `range`, zeroizes the old
    /// buffer, puts the caret after the inserted text, emits `Changed`.
    fn splice(&mut self, range: Range<usize>, text: &str, cx: &mut Context<Self>) {
        let range = self.clamp(range);
        if range.is_empty() && text.is_empty() {
            return;
        }
        let mut next = String::with_capacity(self.content.len() - range.len() + text.len());
        next.push_str(&self.content[..range.start]);
        next.push_str(text);
        next.push_str(&self.content[range.end..]);
        let changed = next != self.content;
        let mut old = std::mem::replace(&mut self.content, next);
        old.zeroize();
        let at = range.start + text.len();
        self.selected = at..at;
        self.reversed = false;
        if changed {
            cx.emit(TextFieldEvent::Changed);
        }
        cx.notify();
    }

    fn clamp(&self, range: Range<usize>) -> Range<usize> {
        let fix = |mut i: usize| {
            i = i.min(self.content.len());
            while !self.content.is_char_boundary(i) {
                i -= 1;
            }
            i
        };
        let (a, b) = (fix(range.start), fix(range.end));
        a.min(b)..a.max(b)
    }

    fn move_to(&mut self, offset: usize, window: &mut Window, cx: &mut Context<Self>) {
        let offset = self.clamp(offset..offset).start;
        self.selected = offset..offset;
        self.reversed = false;
        window.notify_text_selection_changed(&self.focus_handle);
        cx.notify();
    }

    fn select_to(&mut self, offset: usize, window: &mut Window, cx: &mut Context<Self>) {
        let offset = self.clamp(offset..offset).start;
        let anchor = if self.reversed {
            self.selected.end
        } else {
            self.selected.start
        };
        self.reversed = offset < anchor;
        self.selected = anchor.min(offset)..anchor.max(offset);
        window.notify_text_selection_changed(&self.focus_handle);
        cx.notify();
    }

    fn prev_char(&self, at: usize) -> usize {
        self.content[..at]
            .char_indices()
            .next_back()
            .map_or(0, |(i, _)| i)
    }

    fn next_char(&self, at: usize) -> usize {
        self.content[at..]
            .chars()
            .next()
            .map_or(at, |c| at + c.len_utf8())
    }

    /// The start of the word before `at`: a masked field has one word.
    fn prev_word(&self, at: usize) -> usize {
        if self.masked {
            return 0;
        }
        let mut seen_word = false;
        for (i, c) in self.content[..at].char_indices().rev() {
            let is_word = c.is_alphanumeric() || c == '_';
            if seen_word && !is_word {
                return i + c.len_utf8();
            }
            seen_word |= is_word;
        }
        0
    }

    fn next_word(&self, at: usize) -> usize {
        if self.masked {
            return self.content.len();
        }
        let mut seen_word = false;
        for (i, c) in self.content[at..].char_indices() {
            let is_word = c.is_alphanumeric() || c == '_';
            if seen_word && !is_word {
                return at + i;
            }
            seen_word |= is_word;
        }
        self.content.len()
    }

    /// The word around `at`, for a double click.
    fn word_at(&self, at: usize) -> Range<usize> {
        if self.masked {
            return 0..self.content.len();
        }
        let is_word = |c: char| c.is_alphanumeric() || c == '_';
        let start = self.content[..at]
            .char_indices()
            .rev()
            .take_while(|&(_, c)| is_word(c))
            .last()
            .map_or(at, |(i, _)| i);
        let end = self.content[at..]
            .char_indices()
            .find(|&(_, c)| !is_word(c))
            .map_or(self.content.len(), |(i, _)| at + i);
        start..end
    }

    // Actions.

    fn left(&mut self, _: &Left, window: &mut Window, cx: &mut Context<Self>) {
        let to = if self.selected.is_empty() {
            self.prev_char(self.caret())
        } else {
            self.selected.start
        };
        self.move_to(to, window, cx);
    }

    fn right(&mut self, _: &Right, window: &mut Window, cx: &mut Context<Self>) {
        let to = if self.selected.is_empty() {
            self.next_char(self.caret())
        } else {
            self.selected.end
        };
        self.move_to(to, window, cx);
    }

    fn word_left(&mut self, _: &WordLeft, window: &mut Window, cx: &mut Context<Self>) {
        self.move_to(self.prev_word(self.caret()), window, cx);
    }

    fn word_right(&mut self, _: &WordRight, window: &mut Window, cx: &mut Context<Self>) {
        self.move_to(self.next_word(self.caret()), window, cx);
    }

    fn select_left(&mut self, _: &SelectLeft, window: &mut Window, cx: &mut Context<Self>) {
        self.select_to(self.prev_char(self.caret()), window, cx);
    }

    fn select_right(&mut self, _: &SelectRight, window: &mut Window, cx: &mut Context<Self>) {
        self.select_to(self.next_char(self.caret()), window, cx);
    }

    fn select_word_left(&mut self, _: &SelectWordLeft, w: &mut Window, cx: &mut Context<Self>) {
        self.select_to(self.prev_word(self.caret()), w, cx);
    }

    fn select_word_right(&mut self, _: &SelectWordRight, w: &mut Window, cx: &mut Context<Self>) {
        self.select_to(self.next_word(self.caret()), w, cx);
    }

    fn home(&mut self, _: &Home, window: &mut Window, cx: &mut Context<Self>) {
        self.move_to(0, window, cx);
    }

    fn end(&mut self, _: &End, window: &mut Window, cx: &mut Context<Self>) {
        self.move_to(self.content.len(), window, cx);
    }

    fn select_home(&mut self, _: &SelectHome, window: &mut Window, cx: &mut Context<Self>) {
        self.select_to(0, window, cx);
    }

    fn select_end(&mut self, _: &SelectEnd, window: &mut Window, cx: &mut Context<Self>) {
        self.select_to(self.content.len(), window, cx);
    }

    fn select_all(&mut self, _: &SelectAll, window: &mut Window, cx: &mut Context<Self>) {
        self.selected = 0..self.content.len();
        self.reversed = false;
        window.notify_text_selection_changed(&self.focus_handle);
        cx.notify();
    }

    fn delete_to(&mut self, to: usize, window: &mut Window, cx: &mut Context<Self>) {
        let range = if self.selected.is_empty() {
            let at = self.caret();
            at.min(to)..at.max(to)
        } else {
            self.selected.clone()
        };
        if range.is_empty() {
            window.play_system_bell();
            return;
        }
        self.marked = None;
        self.splice(range, "", cx);
        window.notify_text_input_changed(&self.focus_handle);
    }

    fn backspace(&mut self, _: &Backspace, window: &mut Window, cx: &mut Context<Self>) {
        self.delete_to(self.prev_char(self.caret()), window, cx);
    }

    fn delete(&mut self, _: &Delete, window: &mut Window, cx: &mut Context<Self>) {
        self.delete_to(self.next_char(self.caret()), window, cx);
    }

    fn delete_word_left(&mut self, _: &DeleteWordLeft, w: &mut Window, cx: &mut Context<Self>) {
        self.delete_to(self.prev_word(self.caret()), w, cx);
    }

    fn delete_word_right(&mut self, _: &DeleteWordRight, w: &mut Window, cx: &mut Context<Self>) {
        self.delete_to(self.next_word(self.caret()), w, cx);
    }

    fn copy(&mut self, _: &Copy, window: &mut Window, cx: &mut Context<Self>) {
        if self.masked {
            window.play_system_bell();
        } else if !self.selected.is_empty() {
            let text = self.content[self.selected.clone()].to_string();
            cx.write_to_clipboard(ClipboardItem::new_string(text));
        }
    }

    fn cut(&mut self, _: &Cut, window: &mut Window, cx: &mut Context<Self>) {
        if self.masked {
            window.play_system_bell();
        } else if !self.selected.is_empty() {
            self.copy(&Copy, window, cx);
            self.marked = None;
            self.splice(self.selected.clone(), "", cx);
            window.notify_text_input_changed(&self.focus_handle);
        }
    }

    fn paste(&mut self, _: &Paste, window: &mut Window, cx: &mut Context<Self>) {
        let Some(mut text) = cx.read_from_clipboard().and_then(|item| item.text()) else {
            return;
        };
        // One line: line breaks become spaces, other controls go.
        let mut line: String = text
            .chars()
            .filter_map(|c| match c {
                '\r' | '\n' | '\t' => Some(' '),
                c if c.is_control() => None,
                c => Some(c),
            })
            .collect();
        text.zeroize();
        let range = self.marked.take().unwrap_or(self.selected.clone());
        self.splice(range, &line, cx);
        line.zeroize();
        window.notify_text_input_changed(&self.focus_handle);
    }

    fn submit(&mut self, _: &Submit, _: &mut Window, cx: &mut Context<Self>) {
        cx.emit(TextFieldEvent::Submitted);
    }

    fn show_character_palette(
        &mut self,
        _: &ShowCharacterPalette,
        w: &mut Window,
        _: &mut Context<Self>,
    ) {
        w.show_character_palette();
    }

    // Pointer.

    fn index_at(&self, position: Point<Pixels>) -> usize {
        let (Some(bounds), Some(line)) = (self.last_bounds, self.last_layout.as_ref()) else {
            return self.caret();
        };
        if self.content.is_empty() {
            return 0;
        }
        let x = position.x - bounds.left() + self.scroll_x;
        self.display_to_offset(line.closest_index_for_x(x))
    }

    fn on_mouse_down(
        &mut self,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // The field takes the press: an ancestor's mouse-down (the app
        // root's focus-on-click) must not take focus straight back.
        cx.stop_propagation();
        window.focus(&self.focus_handle, cx);
        window.request_virtual_keyboard();
        let at = self.index_at(event.position);
        match event.click_count {
            2 => {
                let word = self.word_at(at);
                self.selected = word;
                self.reversed = false;
                window.notify_text_selection_changed(&self.focus_handle);
                cx.notify();
            }
            n if n >= 3 => self.select_all(&SelectAll, window, cx),
            _ if event.modifiers.shift => self.select_to(at, window, cx),
            _ => self.move_to(at, window, cx),
        }
        self.dragging = true;
    }

    fn on_mouse_move(
        &mut self,
        event: &MouseMoveEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.dragging && event.pressed_button == Some(MouseButton::Left) {
            self.select_to(self.index_at(event.position), window, cx);
        }
    }

    fn on_mouse_up(&mut self, _: &MouseUpEvent, _: &mut Window, _: &mut Context<Self>) {
        self.dragging = false;
    }

    // Display mapping: a masked field draws one bullet per char.

    fn display_text(&self) -> String {
        if self.masked {
            std::iter::repeat_n(BULLET, self.content.chars().count()).collect()
        } else {
            self.content.clone()
        }
    }

    fn offset_to_display(&self, offset: usize) -> usize {
        if self.masked {
            self.content[..offset].chars().count() * BULLET.len_utf8()
        } else {
            offset
        }
    }

    fn display_to_offset(&self, offset: usize) -> usize {
        if self.masked {
            let n = offset / BULLET.len_utf8();
            self.content
                .char_indices()
                .nth(n)
                .map_or(self.content.len(), |(i, _)| i)
        } else {
            offset.min(self.content.len())
        }
    }

    // UTF-16 conversion, at the platform boundary only.

    fn offset_to_utf16(&self, offset: usize) -> usize {
        self.content[..offset.min(self.content.len())]
            .chars()
            .map(char::len_utf16)
            .sum()
    }

    /// An offset inside a surrogate pair rounds down to the char's start.
    fn offset_from_utf16(&self, offset: usize) -> usize {
        let mut units = 0;
        for (i, c) in self.content.char_indices() {
            units += c.len_utf16();
            if units > offset {
                return i;
            }
        }
        self.content.len()
    }

    fn range_to_utf16(&self, r: &Range<usize>) -> Range<usize> {
        self.offset_to_utf16(r.start)..self.offset_to_utf16(r.end)
    }

    fn range_from_utf16(&self, r: &Range<usize>) -> Range<usize> {
        self.clamp(self.offset_from_utf16(r.start)..self.offset_from_utf16(r.end))
    }
}

impl EntityInputHandler for TextField {
    fn text_for_range(
        &mut self,
        range_utf16: Range<usize>,
        actual_range: &mut Option<Range<usize>>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<String> {
        let range = self.range_from_utf16(&range_utf16);
        let actual = self.range_to_utf16(&range);
        let text = if self.masked {
            std::iter::repeat_n(BULLET, actual.len()).collect()
        } else {
            self.content[range].to_string()
        };
        *actual_range = Some(actual);
        Some(text)
    }

    fn selected_text_range(
        &mut self,
        _: bool,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        Some(UTF16Selection {
            range: self.range_to_utf16(&self.selected),
            reversed: self.reversed,
        })
    }

    fn set_selected_text_range(&mut self, r: Range<usize>, w: &mut Window, cx: &mut Context<Self>) {
        self.selected = self.range_from_utf16(&r);
        self.reversed = false;
        w.notify_text_selection_changed(&self.focus_handle);
        cx.notify();
    }

    fn text_length_utf16(&mut self, _: &mut Window, _: &mut Context<Self>) -> Option<usize> {
        Some(self.offset_to_utf16(self.content.len()))
    }

    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        self.marked.as_ref().map(|r| self.range_to_utf16(r))
    }

    fn unmark_text(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.marked = None;
        window.notify_text_input_changed(&self.focus_handle);
        cx.notify();
    }

    fn replace_text_in_range(
        &mut self,
        range_utf16: Option<Range<usize>>,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let range = range_utf16
            .map(|r| self.range_from_utf16(&r))
            .or(self.marked.take())
            .unwrap_or(self.selected.clone());
        self.marked = None;
        // One line: a pasted or typed line break is not part of a field.
        if text.contains(['\n', '\r']) {
            let mut line = text.replace(['\n', '\r'], " ");
            self.splice(range, &line, cx);
            line.zeroize();
        } else {
            self.splice(range, text, cx);
        }
        window.notify_text_input_changed(&self.focus_handle);
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        range_utf16: Option<Range<usize>>,
        text: &str,
        new_selected_utf16: Option<Range<usize>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let range = range_utf16
            .map(|r| self.range_from_utf16(&r))
            .or(self.marked.clone())
            .unwrap_or(self.selected.clone());
        self.splice(range.clone(), text, cx);
        self.marked = (!text.is_empty()).then(|| range.start..range.start + text.len());
        if let Some(sel) = new_selected_utf16 {
            // Relative to the inserted text, in UTF-16 units.
            let base = self.offset_to_utf16(range.start);
            let max = text.encode_utf16().count();
            let r = (base + sel.start.min(max))..(base + sel.end.min(max));
            self.selected = self.range_from_utf16(&r);
            self.reversed = false;
        }
        window.notify_text_input_changed(&self.focus_handle);
        cx.notify();
    }

    fn bounds_for_range(
        &mut self,
        range_utf16: Range<usize>,
        bounds: Bounds<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        let line = self.last_layout.as_ref()?;
        let r = self.range_from_utf16(&range_utf16);
        let x =
            |i: usize| bounds.left() - self.scroll_x + line.x_for_index(self.offset_to_display(i));
        Some(Bounds::from_corners(
            point(x(r.start), bounds.top()),
            point(x(r.end), bounds.bottom()),
        ))
    }

    fn character_index_for_point(
        &mut self,
        p: Point<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<usize> {
        let bounds = self.last_bounds?;
        bounds.localize(&p)?;
        Some(self.offset_to_utf16(self.index_at(p)))
    }
}

impl Render for TextField {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let focused = self.focus_handle.is_focused(window);
        let c = self.colors;
        let mut field = div()
            .id(ElementId::NamedInteger(
                "text-field".into(),
                cx.entity_id().as_u64(),
            ))
            .key_context(KEY_CONTEXT)
            .track_focus(&self.focus_handle)
            .role(if self.masked {
                Role::PasswordInput
            } else {
                Role::TextInput
            })
            .aria_label(self.label.clone())
            .cursor(CursorStyle::IBeam)
            .on_action(cx.listener(Self::backspace))
            .on_action(cx.listener(Self::delete))
            .on_action(cx.listener(Self::delete_word_left))
            .on_action(cx.listener(Self::delete_word_right))
            .on_action(cx.listener(Self::left))
            .on_action(cx.listener(Self::right))
            .on_action(cx.listener(Self::word_left))
            .on_action(cx.listener(Self::word_right))
            .on_action(cx.listener(Self::select_left))
            .on_action(cx.listener(Self::select_right))
            .on_action(cx.listener(Self::select_word_left))
            .on_action(cx.listener(Self::select_word_right))
            .on_action(cx.listener(Self::home))
            .on_action(cx.listener(Self::end))
            .on_action(cx.listener(Self::select_home))
            .on_action(cx.listener(Self::select_end))
            .on_action(cx.listener(Self::select_all))
            .on_action(cx.listener(Self::copy))
            .on_action(cx.listener(Self::cut))
            .on_action(cx.listener(Self::paste))
            .on_action(cx.listener(Self::submit))
            .on_action(cx.listener(Self::show_character_palette))
            .on_mouse_down(MouseButton::Left, cx.listener(Self::on_mouse_down))
            .on_mouse_move(cx.listener(Self::on_mouse_move))
            .on_mouse_up(MouseButton::Left, cx.listener(Self::on_mouse_up))
            .on_mouse_up_out(MouseButton::Left, cx.listener(Self::on_mouse_up))
            // Compact: 28 px tall at a 13 px font, 8 px side padding; the
            // width is the parent's, never under 120 px.
            .w_full()
            .min_w(px(120.))
            .h(px(28.))
            .px(px(8.))
            .flex()
            .items_center()
            .overflow_hidden()
            .rounded(px(6.))
            .border_1()
            .bg(c.background)
            .text_size(px(13.))
            .line_height(px(18.))
            .text_color(c.text)
            // Focus shows as a coloured border plus a 2 px ring; neither
            // changes the field's size.
            .border_color(if focused { c.border_focused } else { c.border })
            .when(focused, |d| {
                d.shadow(vec![gpui::BoxShadow {
                    color: c.border_focused.opacity(0.35),
                    offset: point(px(0.), px(0.)),
                    blur_radius: px(0.),
                    spread_radius: px(2.),
                    inset: false,
                }])
            });
        if !self.placeholder.is_empty() {
            field = field.aria_placeholder(self.placeholder.clone());
        }
        if !self.masked {
            field = field.aria_value(SharedString::from(self.content.clone()));
        }
        field.child(TextLine { field: cx.entity() })
    }
}

/// Draws the field's line of text, selection and caret, and registers the
/// field as the window's input handler while it has focus.
struct TextLine {
    field: Entity<TextField>,
}

struct LinePaint {
    line: ShapedLine,
    selection: Option<PaintQuad>,
    caret: Option<PaintQuad>,
    scroll_x: Pixels,
}

impl Element for TextLine {
    type RequestLayoutState = ();
    type PrepaintState = LinePaint;

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&gpui::InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        let mut style = Style::default();
        style.size.width = relative(1.).into();
        style.size.height = window.line_height().into();
        (window.request_layout(style, [], cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&gpui::InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) -> LinePaint {
        let field = self.field.read(cx);
        let style = window.text_style();
        let c = field.colors;
        let (text, color) = if field.content.is_empty() {
            (field.placeholder.to_string(), c.placeholder)
        } else {
            (field.display_text(), c.text)
        };
        let base = TextRun {
            len: text.len(),
            font: style.font(),
            color,
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        let runs = match field.marked.as_ref() {
            Some(m) if !field.content.is_empty() => {
                let (a, b) = (
                    field.offset_to_display(m.start),
                    field.offset_to_display(m.end),
                );
                [
                    TextRun {
                        len: a,
                        ..base.clone()
                    },
                    TextRun {
                        len: b - a,
                        underline: Some(UnderlineStyle {
                            color: Some(color),
                            thickness: px(1.),
                            wavy: false,
                        }),
                        ..base.clone()
                    },
                    TextRun {
                        len: text.len() - b,
                        ..base
                    },
                ]
                .into_iter()
                .filter(|r| r.len > 0)
                .collect()
            }
            _ => vec![base],
        };
        let font_size = style.font_size.to_pixels(window.rem_size());
        let line = window
            .text_system()
            .shape_line(text.into(), font_size, &runs, None);

        // Keep the caret in view: scroll as little as needed.
        let caret_x = if field.content.is_empty() {
            px(0.)
        } else {
            line.x_for_index(field.offset_to_display(field.caret()))
        };
        let width = bounds.size.width - px(2.);
        let mut scroll_x = field.scroll_x.min((line.width - width).max(px(0.)));
        if caret_x < scroll_x {
            scroll_x = caret_x;
        } else if caret_x > scroll_x + width {
            scroll_x = caret_x - width;
        }
        let x = |i: usize| bounds.left() - scroll_x + line.x_for_index(field.offset_to_display(i));
        let (selection, caret) = if field.selected.is_empty() {
            let left = bounds.left() - scroll_x + caret_x;
            let caret = fill(
                Bounds::new(point(left, bounds.top()), size(px(1.5), bounds.size.height)),
                c.caret,
            );
            (None, Some(caret))
        } else {
            let sel = fill(
                Bounds::from_corners(
                    point(x(field.selected.start), bounds.top()),
                    point(x(field.selected.end), bounds.bottom()),
                ),
                c.selection,
            );
            (Some(sel), None)
        };
        LinePaint {
            line,
            selection,
            caret,
            scroll_x,
        }
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&gpui::InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        paint: &mut LinePaint,
        window: &mut Window,
        cx: &mut App,
    ) {
        let focus = self.field.read(cx).focus_handle.clone();
        window.handle_input(
            &focus,
            ElementInputHandler::new(bounds, self.field.clone()),
            cx,
        );
        let mask = gpui::ContentMask { bounds };
        window.with_content_mask(Some(mask), |window| {
            if let Some(sel) = paint.selection.take() {
                window.paint_quad(sel);
            }
            let origin = point(bounds.left() - paint.scroll_x, bounds.top());
            // A failed glyph draw leaves the line blank; nothing to recover.
            let _ = paint.line.paint(
                origin,
                window.line_height(),
                gpui::TextAlign::Left,
                None,
                window,
                cx,
            );
            if focus.is_focused(window)
                && let Some(caret) = paint.caret.take()
            {
                window.paint_quad(caret);
            }
        });
        let line = paint.line.clone();
        let scroll_x = paint.scroll_x;
        self.field.update(cx, |f, _| {
            f.last_layout = Some(line);
            f.last_bounds = Some(bounds);
            f.scroll_x = scroll_x;
        });
    }
}

#[cfg(all(test, feature = "gpui-tests"))]
mod tests {
    use super::*;
    use gpui::{Modifiers, TestAppContext, VisualTestContext, rgb, rgba};

    struct Host {
        field: Entity<TextField>,
        events: Vec<TextFieldEvent>,
    }

    impl Render for Host {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div().w(px(300.)).p(px(10.)).child(self.field.clone())
        }
    }

    fn colors() -> TextFieldColors {
        TextFieldColors {
            text: rgb(0x1f2328).into(),
            placeholder: rgb(0x8c959f).into(),
            background: rgb(0xffffff).into(),
            border: rgb(0xd0d7de).into(),
            border_focused: rgb(0x0969da).into(),
            selection: rgba(0x0969da40).into(),
            caret: rgb(0x0969da).into(),
        }
    }

    fn open(
        app: &mut TestAppContext,
        masked: bool,
    ) -> (Entity<Host>, Entity<TextField>, &mut VisualTestContext) {
        app.update(bind_keys);
        let (host, cx) = app.add_window_view(|window, cx| {
            let field = cx.new(|cx| {
                let f = TextField::new("Name", colors(), cx).placeholder("Type here");
                if masked { f.masked() } else { f }
            });
            cx.subscribe(&field, |host: &mut Host, _, e, _| host.events.push(*e))
                .detach();
            window.focus(&field.focus_handle(cx), cx);
            Host {
                field,
                events: Vec::new(),
            }
        });
        cx.run_until_parked();
        let field = cx.read(|cx| host.read(cx).field.clone());
        (host, field, cx)
    }

    fn text(field: &Entity<TextField>, cx: &mut VisualTestContext) -> String {
        cx.read(|cx| field.read(cx).content.clone())
    }

    fn sel(field: &Entity<TextField>, cx: &mut VisualTestContext) -> Range<usize> {
        cx.read(|cx| field.read(cx).selected.clone())
    }

    /// A parent that takes focus on any mouse-down, as the app root does.
    struct Grabby {
        root: FocusHandle,
        field: Entity<TextField>,
    }

    impl Render for Grabby {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            div()
                .track_focus(&self.root)
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, _, window, cx| window.focus(&this.root, cx)),
                )
                .size_full()
                .p(px(10.))
                .child(div().w(px(300.)).child(self.field.clone()))
        }
    }

    #[test]
    fn a_click_on_the_field_is_not_taken_by_its_parent() {
        let mut app = TestAppContext::single();
        app.update(bind_keys);
        let (host, cx) = app.add_window_view(|window, cx| {
            let root = cx.focus_handle();
            window.focus(&root, cx);
            Grabby {
                root,
                field: cx.new(|cx| TextField::new("Search", colors(), cx)),
            }
        });
        cx.run_until_parked();
        cx.simulate_click(gpui::point(px(40.), px(24.)), Modifiers::none());
        cx.run_until_parked();
        let field = cx.read(|cx| host.read(cx).field.clone());
        assert!(
            cx.update(|window, cx| field.focus_handle(cx).is_focused(window)),
            "the click focuses the field, not the parent"
        );
        cx.simulate_input("cash");
        assert_eq!(text(&field, cx), "cash");
        // Escape-style restore: the parent can take focus back.
        cx.update(|window, cx| window.focus(&host.read(cx).root.clone(), cx));
        cx.simulate_input("x");
        assert_eq!(text(&field, cx), "cash");
    }

    #[test]
    fn typing_and_keyboard_editing() {
        let mut app = TestAppContext::single();
        let (host, field, cx) = open(&mut app, false);
        cx.simulate_input("hello world");
        assert_eq!(text(&field, cx), "hello world");
        cx.simulate_keystrokes("left left");
        assert_eq!(sel(&field, cx), 9..9);
        cx.simulate_keystrokes("backspace");
        assert_eq!(text(&field, cx), "hello wold");
        cx.simulate_keystrokes("delete");
        assert_eq!(text(&field, cx), "hello wod");
        cx.simulate_keystrokes("home");
        assert_eq!(sel(&field, cx), 0..0);
        cx.simulate_keystrokes("shift-right shift-right");
        assert_eq!(sel(&field, cx), 0..2);
        cx.simulate_input("J");
        assert_eq!(text(&field, cx), "Jllo wod");
        cx.simulate_keystrokes("end shift-left shift-left shift-left");
        assert_eq!(cx.read(|cx| field.read(cx).selection()), (5..8, true));
        cx.simulate_keystrokes("right");
        assert_eq!(sel(&field, cx), 8..8);
        let [wb, _, wl, _, _, wsr] = word_keys();
        cx.simulate_keystrokes(wl);
        assert_eq!(sel(&field, cx), 5..5);
        cx.simulate_keystrokes(wb);
        assert_eq!(text(&field, cx), "wod");
        cx.simulate_keystrokes(wsr);
        assert_eq!(sel(&field, cx), 0..3);
        cx.simulate_keystrokes("enter");
        let events = cx.read(|cx| host.read(cx).events.clone());
        assert_eq!(events.last(), Some(&TextFieldEvent::Submitted));
        assert!(
            events
                .iter()
                .filter(|e| **e == TextFieldEvent::Changed)
                .count()
                >= 4
        );
        // A caret move alone emits nothing.
        let before = cx.read(|cx| host.read(cx).events.len());
        cx.simulate_keystrokes("home end left");
        assert_eq!(cx.read(|cx| host.read(cx).events.len()), before);
    }

    #[test]
    fn clipboard_round_trip_plain() {
        let mut app = TestAppContext::single();
        let (_, field, cx) = open(&mut app, false);
        cx.simulate_input("abc def");
        cx.simulate_keystrokes("secondary-a secondary-c");
        assert_eq!(
            cx.read_from_clipboard().and_then(|c| c.text()).as_deref(),
            Some("abc def")
        );
        cx.simulate_keystrokes("secondary-x");
        assert_eq!(text(&field, cx), "");
        cx.write_to_clipboard(ClipboardItem::new_string("one\ntwo\u{7}".into()));
        cx.simulate_keystrokes("secondary-v");
        assert_eq!(text(&field, cx), "one two");
    }

    #[test]
    fn masked_field_never_exposes_its_text() {
        let mut app = TestAppContext::single();
        let (host, field, cx) = open(&mut app, true);
        cx.write_to_clipboard(ClipboardItem::new_string("sentinel".into()));
        cx.simulate_input("hunter2é😀");
        cx.simulate_keystrokes("secondary-a secondary-c secondary-x");
        assert_eq!(
            cx.read_from_clipboard().and_then(|c| c.text()).as_deref(),
            Some("sentinel")
        );
        assert_eq!(text(&field, cx), "hunter2é😀", "cut did nothing");
        let (shown, debug, plain) = cx.read(|cx| {
            let f = field.read(cx);
            (f.display_text(), format!("{f:?}"), f.text().to_string())
        });
        assert_eq!(shown, "•".repeat(9));
        assert!(!debug.contains("hunter"), "{debug}");
        assert_eq!(plain, "");
        // The platform's view of the text is bullets, in UTF-16 units.
        let seen = field.update_in(cx, |f, w, cx| {
            let mut actual = None;
            f.text_for_range(0..100, &mut actual, w, cx)
                .map(|t| (t, actual))
        });
        assert_eq!(seen, Some(("•".repeat(10), Some(0..10))));
        // A word move covers the whole passphrase.
        cx.simulate_keystrokes("end");
        let [_, _, wl, ..] = word_keys();
        cx.simulate_keystrokes(wl);
        assert_eq!(sel(&field, cx), 0..0);
        let secret = field.update(cx, |f, cx| f.take_secret(cx));
        assert_eq!(secret.0, "hunter2é😀");
        assert_eq!(format!("{secret:?}"), "Secret(…)");
        assert_eq!(text(&field, cx), "");
        let events = cx.read(|cx| host.read(cx).events.clone());
        assert_eq!(events.last(), Some(&TextFieldEvent::Changed));
    }

    #[test]
    fn ime_composition_uses_utf16_offsets() {
        let mut app = TestAppContext::single();
        let (_, field, cx) = open(&mut app, false);
        cx.simulate_input("a😀");
        // Compose "にほ" after the emoji: UTF-16 offset 3 (a=1, 😀=2).
        field.update_in(cx, |f, w, cx| {
            assert_eq!(f.text_length_utf16(w, cx), Some(3));
            f.replace_and_mark_text_in_range(None, "\u{306b}", Some(1..1), w, cx);
            f.replace_and_mark_text_in_range(None, "\u{306b}\u{307b}", Some(2..2), w, cx);
            assert_eq!(f.marked_text_range(w, cx), Some(3..5));
            assert_eq!(
                f.selected_text_range(false, w, cx).map(|s| s.range),
                Some(5..5)
            );
            f.replace_text_in_range(None, "\u{65e5}\u{672c}", w, cx);
            assert_eq!(f.marked_text_range(w, cx), None);
            let mut actual = None;
            assert_eq!(
                f.text_for_range(1..3, &mut actual, w, cx).as_deref(),
                Some("😀")
            );
            // Half a surrogate pair rounds to a char boundary.
            f.set_selected_text_range(2..4, w, cx);
        });
        assert_eq!(text(&field, cx), "a😀\u{65e5}\u{672c}");
        assert_eq!(sel(&field, cx), 1..8);
        field.update_in(cx, |f, w, cx| {
            f.replace_and_mark_text_in_range(Some(0..1), "x", None, w, cx);
            f.unmark_text(w, cx);
        });
        assert_eq!(text(&field, cx), "x😀\u{65e5}\u{672c}");
        cx.run_until_parked();
        // Bounds for a range sit inside the field.
        let b = field.update_in(cx, |f, w, cx| {
            let bounds = f.last_bounds.expect("drawn");
            (
                bounds,
                f.bounds_for_range(0..1, bounds, w, cx).expect("laid out"),
            )
        });
        assert!(b.1.left() >= b.0.left() && b.1.right() > b.1.left());
    }

    #[test]
    fn pointer_places_caret_drags_and_double_clicks() {
        let mut app = TestAppContext::single();
        let (_, field, cx) = open(&mut app, false);
        cx.simulate_input("alpha beta");
        cx.run_until_parked();
        let (bounds, line) = cx.read(|cx| {
            let f = field.read(cx);
            (
                f.last_bounds.expect("drawn"),
                f.last_layout.clone().expect("laid out"),
            )
        });
        let at = |i: usize| point(bounds.left() + line.x_for_index(i), bounds.center().y);
        cx.simulate_click(at(2), Modifiers::none());
        assert_eq!(sel(&field, cx), 2..2);
        cx.simulate_mouse_down(at(1), MouseButton::Left, Modifiers::none());
        cx.simulate_mouse_move(at(8), MouseButton::Left, Modifiers::none());
        cx.simulate_mouse_up(at(8), MouseButton::Left, Modifiers::none());
        assert_eq!(sel(&field, cx), 1..8);
        cx.simulate_click(at(3), Modifiers::shift());
        assert_eq!(sel(&field, cx), 1..3);
        cx.simulate_event(MouseDownEvent {
            position: at(7),
            modifiers: Modifiers::none(),
            button: MouseButton::Left,
            click_count: 2,
            first_mouse: false,
        });
        cx.simulate_mouse_up(at(7), MouseButton::Left, Modifiers::none());
        assert_eq!(sel(&field, cx), 6..10);
        // The platform's point-to-index query agrees.
        let i = field.update_in(cx, |f, w, cx| f.character_index_for_point(at(4), w, cx));
        assert_eq!(i, Some(4));
    }

    #[test]
    fn narrow_field_scrolls_to_keep_caret_visible() {
        let mut app = TestAppContext::single();
        let (_, field, cx) = open(&mut app, false);
        cx.simulate_input(&"x".repeat(200));
        cx.run_until_parked();
        let (scroll, bounds, caret_x) = cx.read(|cx| {
            let f = field.read(cx);
            let line = f.last_layout.as_ref().expect("laid out");
            (
                f.scroll_x,
                f.last_bounds.expect("drawn"),
                line.x_for_index(200),
            )
        });
        assert!(scroll > px(0.));
        assert!(caret_x - scroll <= bounds.size.width);
        cx.simulate_keystrokes("home");
        cx.run_until_parked();
        assert_eq!(cx.read(|cx| field.read(cx).scroll_x), px(0.));
    }

    #[test]
    fn focus_and_tab_stop() {
        let mut app = TestAppContext::single();
        let (_, field, cx) = open(&mut app, false);
        let focused = field.update_in(cx, |f, w, _| f.focus_handle.is_focused(w));
        assert!(focused);
        field.update_in(cx, |_, w, cx| w.blur(cx));
        cx.simulate_input("ignored");
        assert_eq!(text(&field, cx), "");
    }

    #[test]
    fn set_text_and_clear_emit_once() {
        let mut app = TestAppContext::single();
        let (host, field, cx) = open(&mut app, false);
        field.update(cx, |f, cx| f.set_text("abc", cx));
        field.update(cx, |f, cx| f.set_text("abc", cx));
        field.update(cx, |f, cx| f.clear(cx));
        cx.run_until_parked();
        let events = cx.read(|cx| host.read(cx).events.clone());
        assert_eq!(
            events,
            vec![TextFieldEvent::Changed, TextFieldEvent::Changed]
        );
    }
}
