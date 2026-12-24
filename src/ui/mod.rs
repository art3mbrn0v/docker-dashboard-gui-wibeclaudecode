//! Small pieces that the pages and dialogs are made of.

pub mod ask;
pub mod job;
pub mod message_bar;
pub mod output;
pub mod table;
pub mod turn;

use std::cell::Cell;
use std::rc::Rc;

use adw::gtk::{self, glib, pango};
use adw::prelude::*;

/// A signal handler that does not keep its owner alive.
pub fn on<T: 'static, W: ?Sized>(
    owner: &Rc<T>,
    run: impl Fn(&Rc<T>, &W) + 'static,
) -> impl Fn(&W) + 'static {
    let owner = Rc::downgrade(owner);
    move |widget| {
        if let Some(owner) = owner.upgrade() {
            run(&owner, widget);
        }
    }
}

/// Like [`on`] for work that takes time. The owner stays alive until it is done.
pub fn on_async<T: 'static, W: ?Sized, F: Future<Output = ()> + 'static>(
    owner: &Rc<T>,
    run: impl Fn(Rc<T>) -> F + 'static,
) -> impl Fn(&W) + 'static {
    on(owner, move |owner, _| {
        glib::spawn_future_local(run(owner.clone()));
    })
}

/// Keeps what stands behind a dialog alive as long as the dialog is open.
pub fn keep_until_closed<T: 'static>(dialog: &adw::Dialog, value: T) {
    let value = Cell::new(Some(value));
    dialog.connect_closed(move |_| drop(value.take()));
}

/// The window a widget is in, for the file dialogs of the system.
pub fn window_of(widget: &impl IsA<gtk::Widget>) -> Option<gtk::Window> {
    widget.root().and_downcast()
}

pub fn margins<W: IsA<gtk::Widget>>(widget: W, vertical: i32, sides: i32) -> W {
    widget.set_margin_top(vertical);
    widget.set_margin_bottom(vertical);
    widget.set_margin_start(sides);
    widget.set_margin_end(sides);
    widget
}

/// A horizontal box.
pub fn line(spacing: i32) -> gtk::Box {
    gtk::Box::new(gtk::Orientation::Horizontal, spacing)
}

/// A vertical box.
pub fn stack_of(spacing: i32) -> gtk::Box {
    gtk::Box::new(gtk::Orientation::Vertical, spacing)
}

/// Scrolls down only: the content is as wide as the window lets it be.
pub fn scroll(child: &impl IsA<gtk::Widget>) -> gtk::ScrolledWindow {
    gtk::ScrolledWindow::builder()
        .hscrollbar_policy(gtk::PolicyType::Never)
        .vexpand(true)
        .child(child)
        .build()
}

/// Like `adw::PreferencesPage`, but wide enough for a table.
pub fn wide_page(content: &gtk::Box) -> gtk::ScrolledWindow {
    let clamp = adw::Clamp::builder().maximum_size(900).child(content);
    scroll(&clamp.build())
}

/// Content of a dialog under its header bar.
pub fn with_header(content: &impl IsA<gtk::Widget>) -> adw::ToolbarView {
    let view = adw::ToolbarView::builder().content(content).build();
    view.add_top_bar(&adw::HeaderBar::new());
    view
}

pub fn boxed_list() -> gtk::ListBox {
    gtk::ListBox::builder()
        .selection_mode(gtk::SelectionMode::None)
        .css_classes(["boxed-list"])
        .build()
}

pub fn icon_button(icon: &str, tooltip: &str) -> gtk::Button {
    gtk::Button::builder()
        .icon_name(icon)
        .tooltip_text(tooltip)
        .valign(gtk::Align::Center)
        .css_classes(["flat"])
        .build()
}

/// The button of a dialog or a page that does its main work.
pub fn main_button(label: &str) -> gtk::Button {
    gtk::Button::builder()
        .label(label)
        .css_classes(["suggested-action"])
        .build()
}

/// A message of any length, which can be copied.
pub fn message() -> gtk::Label {
    gtk::Label::builder()
        .xalign(0.0)
        .hexpand(true)
        .wrap(true)
        .wrap_mode(pango::WrapMode::WordChar)
        .selectable(true)
        .build()
}

/// The same about something that went wrong.
pub fn error_message(text: &str) -> gtk::Label {
    let message = message();
    message.set_label(text);
    message.add_css_class("error");
    message
}

/// A row whose texts are shown as they are: names and messages may contain < and &.
/// This has to be said before the texts are set.
pub fn plain_row(title: &str, subtitle: &str) -> adw::ActionRow {
    let row = adw::ActionRow::builder().use_markup(false).build();
    row.set_title(title);
    row.set_subtitle(subtitle);
    row
}

/// A row that opens something.
pub fn link_row(title: &str, subtitle: &str) -> adw::ActionRow {
    let row = plain_row(title, subtitle);
    row.set_activatable(true);
    row.add_suffix(&gtk::Image::from_icon_name("go-next-symbolic"));
    row
}

/// Local time of day, "20:51", from seconds since 1970.
pub fn clock(time: i64) -> String {
    glib::DateTime::from_unix_local(time)
        .and_then(|t| t.format("%H:%M"))
        .map(Into::into)
        .unwrap_or_default()
}

/// Seconds since 1970.
pub fn now() -> i64 {
    glib::real_time() / 1_000_000
}

/// How many items two lists have in common at their start and, after that, at their end.
/// What lies between has changed.
pub fn common_ends<T>(old: &[T], new: &[T], same: impl Fn(&T, &T) -> bool) -> (usize, usize) {
    let pairs = old.iter().zip(new);
    let head = pairs.take_while(|(a, b)| same(a, b)).count();
    let pairs = old[head..].iter().rev().zip(new[head..].iter().rev());
    let tail = pairs.take_while(|(a, b)| same(a, b)).count();
    (head, tail)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_middle_has_changed() {
        let ends = |old: &str, new: &str| common_ends(old.as_bytes(), new.as_bytes(), u8::eq);
        assert_eq!(ends("abcd", "abxd"), (2, 1));
        assert_eq!(ends("abab", "ab"), (2, 0));
        assert_eq!(ends("same", "same"), (4, 0));
        assert_eq!(ends("", "new"), (0, 0));
        assert_eq!(ends("bcd", "abcd"), (0, 3));
    }
}
