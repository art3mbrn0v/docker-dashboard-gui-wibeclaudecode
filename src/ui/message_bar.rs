//! A red line of text that slides in and stays until it is dismissed.

use adw::gtk;
use adw::prelude::*;

use super::{error_message, icon_button, line};

pub struct MessageBar {
    pub widget: gtk::Revealer,
    dismiss: gtk::Button,
    text: gtk::Label,
}

impl MessageBar {
    pub fn new(transition: gtk::RevealerTransitionType) -> Self {
        let text = error_message("");
        let dismiss = icon_button("window-close-symbolic", "Dismiss");
        dismiss.add_css_class("circular");
        let icon = gtk::Image::from_icon_name("dialog-warning-symbolic");
        icon.add_css_class("error");
        let line = line(12);
        line.set_margin_top(4);
        line.set_margin_bottom(4);
        line.set_margin_start(12);
        line.set_margin_end(6);
        line.append(&icon);
        line.append(&text);
        line.append(&dismiss);
        let widget = gtk::Revealer::builder()
            .transition_type(transition)
            .child(&line)
            .build();
        Self {
            widget,
            dismiss,
            text,
        }
    }

    /// What to forget when the user has read the lines. It has to call `show` itself.
    pub fn on_dismiss(&self, run: impl Fn(&gtk::Button) + 'static) {
        self.dismiss.connect_clicked(run);
    }

    /// Shows these lines, or hides the bar if there are none.
    pub fn show(&self, lines: &[String]) {
        if !lines.is_empty() {
            self.text.set_label(&lines.join("\n"));
        }
        self.widget.set_reveal_child(!lines.is_empty());
    }
}
