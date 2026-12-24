//! The picture of the links, with the same in words below it.

use adw::gtk::{self, cairo};
use adw::prelude::*;

use super::{Link, Member, describe, links, places, problems};
use crate::ui::{margins, plain_row, scroll, stack_of, with_header};

const WIDTH: i32 = 190;
const HEIGHT: i32 = 60;
/// Between two members: room for the arrows, and between two rows.
const GAP: (i32, i32) = (84, 28);

/// Opens the map of these members in a window.
pub fn open(parent: &impl IsA<gtk::Widget>, title: &str, members: &[Member]) {
    let dialog = adw::Dialog::builder()
        .title(title)
        .content_width(1000)
        .content_height(640)
        .child(&with_header(&scroll(&content(members))))
        .build();
    dialog.present(Some(parent));
}

/// The picture and the words.
pub fn content(members: &[Member]) -> gtk::Box {
    let all = margins(stack_of(24), 18, 18);
    if members.is_empty() {
        all.append(&adw::StatusPage::builder().title("Nothing to Show").build());
        return all;
    }
    let links = links(members);
    let picture = gtk::ScrolledWindow::builder()
        .vscrollbar_policy(gtk::PolicyType::Never)
        .propagate_natural_width(true)
        .halign(gtk::Align::Center)
        .child(&picture(members, &links))
        .build();
    all.append(&picture);

    let problems = problems(members, &links);
    if !problems.is_empty() {
        let group = adw::PreferencesGroup::builder()
            .title("Worth a Look")
            .build();
        for problem in &problems {
            let row = plain_row(problem, "");
            row.set_title_lines(0);
            let icon = gtk::Image::from_icon_name("dialog-warning-symbolic");
            icon.add_css_class("warning");
            row.add_prefix(&icon);
            group.add(&row);
        }
        all.append(&group);
    }
    let group = adw::PreferencesGroup::builder().title("Links").build();
    if links.is_empty() {
        let hint = "One container uses another if it starts after it, or if a variable holds \
                    its name as an address.";
        group.add(&plain_row("No Links Found", hint));
    }
    for link in &links {
        let title = format!("{} → {}", members[link.from].name, members[link.to].name);
        group.add(&plain_row(&title, &describe(link)));
    }
    all.append(&group);
    all
}

fn picture(members: &[Member], links: &[Link]) -> gtk::Fixed {
    let corners: Vec<(f64, f64)> = places(members.len(), links)
        .into_iter()
        .map(|(column, row)| {
            let x = column as i32 * (WIDTH + GAP.0);
            let y = row as i32 * (HEIGHT + GAP.1);
            (f64::from(x + 2), f64::from(y + 2))
        })
        .collect();
    let far = |pick: fn(&(f64, f64)) -> f64| corners.iter().map(pick).fold(0.0, f64::max);
    let arrows = gtk::DrawingArea::builder()
        .content_width(far(|c| c.0) as i32 + WIDTH + 2)
        .content_height(far(|c| c.1) as i32 + HEIGHT + 2)
        .build();
    let lines: Vec<Line> = links
        .iter()
        .map(|link| Line {
            from: corners[link.from],
            to: corners[link.to],
            works: !link.networks.is_empty(),
        })
        .collect();
    arrows.set_draw_func(move |area, context, _, _| {
        for line in &lines {
            // A picture without one line is better than no picture.
            let _ = line.draw(area, context);
        }
    });
    let picture = gtk::Fixed::new();
    picture.put(&arrows, 0.0, 0.0);
    for (member, (x, y)) in members.iter().zip(&corners) {
        picture.put(&card(member), *x, *y);
    }
    picture
}

fn card(member: &Member) -> gtk::Box {
    let text = |text: &str, class: &str| {
        gtk::Label::builder()
            .label(text)
            .xalign(0.0)
            .ellipsize(gtk::pango::EllipsizeMode::End)
            .css_classes([class])
            .build()
    };
    let card = stack_of(2);
    card.add_css_class("card");
    card.set_size_request(WIDTH, HEIGHT);
    let name = margins(text(&member.name, "heading"), 0, 12);
    name.set_margin_top(10);
    card.append(&name);
    let (note, class) = match member.is_running {
        Some(false) => ("not running", "error"),
        _ => (member.image.as_str(), "dim-label"),
    };
    let note = margins(text(note, class), 0, 12);
    note.add_css_class("caption");
    card.append(&note);
    card.set_tooltip_text(Some(&format!(
        "{}\nNetworks: {}",
        member.image,
        member.networks.join(", ")
    )));
    card
}

struct Line {
    from: (f64, f64),
    to: (f64, f64),
    /// Without a common network it is broken and red.
    works: bool,
}

impl Line {
    fn draw(&self, area: &gtk::DrawingArea, context: &cairo::Context) -> Result<(), cairo::Error> {
        let color = area.color();
        let (red, green, blue) = if self.works {
            (color.red(), color.green(), color.blue())
        } else {
            (0.88, 0.11, 0.14)
        };
        context.set_source_rgba(
            f64::from(red),
            f64::from(green),
            f64::from(blue),
            if self.works { 0.55 } else { 1.0 },
        );
        context.set_line_width(1.6);
        context.set_dash(if self.works { &[] } else { &[5.0, 4.0] }, 0.0);
        let (width, middle) = (f64::from(WIDTH), f64::from(HEIGHT) / 2.0);
        let start = (self.from.0 + width, self.from.1 + middle);
        let end = (self.to.0, self.to.1 + middle);
        // The farther the way, the wider the curve; also for one that leads back.
        let bend = ((end.0 - start.0).abs() / 2.0).max(f64::from(GAP.0) / 2.0);
        context.move_to(start.0, start.1);
        context.curve_to(
            start.0 + bend,
            start.1,
            end.0 - bend,
            end.1,
            end.0 - 7.0,
            end.1,
        );
        context.stroke()?;
        context.set_dash(&[], 0.0);
        context.move_to(end.0 - 1.0, end.1);
        context.line_to(end.0 - 10.0, end.1 - 5.0);
        context.line_to(end.0 - 10.0, end.1 + 5.0);
        context.close_path();
        context.fill()
    }
}
