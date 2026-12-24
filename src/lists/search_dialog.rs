//! Finding an image on Docker Hub, choosing a tag and pulling it. Images of other
//! registries are pulled by their full name.

use std::rc::Rc;
use std::time::Duration;

use adw::gtk::{self, glib, pango};
use adw::prelude::*;

use crate::docker::hub::{self, Found, Tag};
use crate::docker::{names, units};
use crate::ui::job::{self, Job};
use crate::ui::turn::Turn;
use crate::ui::{
    boxed_list, keep_until_closed, main_button, margins, on, plain_row, scroll, stack_of,
    with_header,
};

/// A pause in typing after which the search starts.
const TYPING: Duration = Duration::from_millis(500);

struct Search {
    navigation: adw::NavigationView,
    /// The row for pulling exactly what is typed, and the list around it.
    exact: adw::ActionRow,
    exact_list: gtk::ListBox,
    results: Pane,
    /// Shown while nothing is searched.
    hint: String,
    turn: Turn,
    pulled: Rc<dyn Fn()>,
}

/// A list, or a text in place of it.
struct Pane {
    stack: gtk::Stack,
    list: gtk::ListBox,
    status: adw::StatusPage,
}

impl Pane {
    fn new() -> Self {
        let list = margins(boxed_list(), 6, 18);
        list.set_margin_bottom(18);
        list.set_valign(gtk::Align::Start);
        let status = adw::StatusPage::new();
        let stack = gtk::Stack::builder().vexpand(true).build();
        stack.add_named(&status, Some("status"));
        stack.add_named(&scroll(&list), Some("list"));
        stack.add_named(&adw::Spinner::new(), Some("loading"));
        Self {
            stack,
            list,
            status,
        }
    }

    fn wait(&self) {
        self.stack.set_visible_child_name("loading");
    }

    /// Fills the list, or says why it is empty.
    fn show<T>(
        &self,
        answer: Result<Vec<T>, String>,
        [failed, empty]: [&str; 2],
        row: impl Fn(T) -> adw::ActionRow,
    ) {
        self.list.remove_all();
        match answer {
            Err(problem) => self.say(failed, &problem),
            Ok(items) if items.is_empty() => self.say(empty, ""),
            Ok(items) => {
                for item in items {
                    self.list.append(&row(item));
                }
                self.stack.set_visible_child_name("list");
            }
        }
    }

    fn say(&self, title: &str, text: &str) {
        self.status.set_title(title);
        self.status
            .set_description(Some(&glib::markup_escape_text(text)));
        self.stack.set_visible_child_name("status");
    }
}

/// `registries` are addresses from Settings; `pulled` is called after every new image.
pub fn open(parent: &impl IsA<gtk::Widget>, registries: &[&str], pulled: impl Fn() + 'static) {
    let entry = search_field("nginx, postgres, or a full name with a tag");
    let exact = plain_row("", "");
    let pull = pull_button();
    exact.add_suffix(&pull);
    let exact_list = margins(boxed_list(), 6, 18);
    exact_list.set_visible(false);
    exact_list.append(&exact);
    let hint = if registries.is_empty() {
        "For another registry write its address in front, like registry.local:5000/app:1.2"
            .to_owned()
    } else {
        format!(
            "For your registries write the address in front: {}",
            registries.join(", ")
        )
    };
    let search = Rc::new(Search {
        navigation: adw::NavigationView::new(),
        exact,
        exact_list,
        results: Pane::new(),
        hint,
        turn: Turn::default(),
        pulled: Rc::new(pulled),
    });
    search.show_hint();
    let content = stack_of(0);
    content.append(&entry);
    content.append(&search.exact_list);
    content.append(&search.results.stack);
    let page = adw::NavigationPage::new(&with_header(&content), "Find an Image");
    search.navigation.add(&page);
    let dialog = adw::Dialog::builder()
        .title("Find an Image")
        .content_width(760)
        .content_height(600)
        .child(&search.navigation)
        .focus_widget(&entry)
        .build();
    pull.connect_clicked(on(&search, |search, _| search.pull(&search.exact.title())));
    entry.connect_changed(on(&search, |search, entry: &gtk::SearchEntry| {
        search.typed(entry.text().trim());
    }));
    keep_until_closed(&dialog, search);
    dialog.present(Some(parent));
}

fn search_field(hint: &str) -> gtk::SearchEntry {
    let field = gtk::SearchEntry::builder()
        .placeholder_text(hint)
        .hexpand(true)
        .build();
    margins(field, 6, 18)
}

fn pull_button() -> gtk::Button {
    let button = main_button("Pull");
    button.set_valign(gtk::Align::Center);
    button
}

impl Search {
    fn show_hint(&self) {
        self.results.say("Search Docker Hub", &self.hint);
    }

    fn typed(self: &Rc<Self>, text: &str) {
        let turn = self.turn.next();
        let exact = names::check_image(text).ok();
        self.exact_list.set_visible(exact.is_some());
        if let Some(name) = exact {
            let name = names::with_tag(&name);
            self.exact.set_subtitle(&format!("docker pull {name}"));
            self.exact.set_title(&name);
        }
        if text.is_empty() {
            return self.show_hint();
        }
        // A tag is not a part of the name for the search.
        let words = text.rsplit_once(':').map_or(text, |(name, _)| name);
        let (search, words) = (self.clone(), words.to_owned());
        glib::spawn_future_local(async move {
            glib::timeout_future(TYPING).await;
            if !turn.is_current() {
                return;
            }
            search.results.wait();
            let answer = hub::search(&words).await;
            if turn.is_current() {
                let messages = ["Cannot Search", "Nothing Found"];
                let row = |image| search.result(image);
                search.results.show(answer, messages, row);
            }
        });
    }

    fn result(self: &Rc<Self>, image: Found) -> adw::ActionRow {
        let row = plain_row(&image.name, &image.description);
        row.set_activatable(true);
        row.set_subtitle_lines(2);
        let logo = adw::Avatar::new(40, Some(&image.name), true);
        row.add_prefix(&logo);
        if image.official {
            row.add_suffix(&small("Official", "accent"));
        }
        let mut facts = format!("★ {}", image.stars);
        if !image.pulls.is_empty() {
            facts = format!("{} pulls   {facts}", image.pulls);
        }
        row.add_suffix(&small(&facts, "dim-label"));
        row.add_suffix(&gtk::Image::from_icon_name("go-next-symbolic"));
        glib::spawn_future_local(async move {
            if let Some(texture) = hub::logo(&image.logo).await {
                logo.set_custom_image(Some(&texture));
            }
        });
        row.connect_activated(on(self, move |search, _| search.open_tags(&image.name)));
        row
    }

    fn open_tags(self: &Rc<Self>, name: &str) {
        let filter = search_field("Filter tags, for example alpine");
        let pane = Rc::new(Pane::new());
        let content = stack_of(0);
        content.append(&filter);
        content.append(&pane.stack);
        let page = adw::NavigationPage::new(&with_header(&content), name);
        self.navigation.push(&page);
        let turn = Turn::default();
        let name = name.to_owned();
        let load = on(self, move |search, (filter, delay): &(String, Duration)| {
            let turn = turn.next();
            let (search, pane) = (search.clone(), pane.clone());
            let (name, filter, delay) = (name.clone(), filter.clone(), *delay);
            pane.wait();
            glib::spawn_future_local(async move {
                glib::timeout_future(delay).await;
                if !turn.is_current() {
                    return;
                }
                let answer = hub::tags(&name, &filter).await;
                if turn.is_current() {
                    let messages = ["Cannot Load Tags", "No Such Tags"];
                    pane.show(answer, messages, |tag| search.tag(&name, &tag));
                }
            });
        });
        load(&(String::new(), Duration::ZERO));
        filter.connect_changed(move |filter| load(&(filter.text().trim().to_owned(), TYPING)));
    }

    fn tag(self: &Rc<Self>, image: &str, tag: &Tag) -> adw::ActionRow {
        let day = tag.last_updated.as_deref().and_then(|time| time.get(..10));
        let mut facts = vec![day.unwrap_or_default().to_owned(), tag.processors()];
        facts.retain(|fact| !fact.is_empty());
        let row = plain_row(&tag.name, &facts.join(" · "));
        if tag.full_size > 0 {
            row.add_suffix(&small(&units::readable(tag.full_size as f64), "dim-label"));
        }
        let button = pull_button();
        let full = format!("{image}:{}", tag.name);
        button.set_tooltip_text(Some(&format!("docker pull {full}")));
        button.connect_clicked(on(self, move |search, _| search.pull(&full)));
        row.add_suffix(&button);
        row
    }

    fn pull(&self, name: &str) {
        let Ok(name) = names::check_image(name) else {
            return;
        };
        let job = Job::new(format!("Pulling {name}"), &["docker", "pull", &name]);
        let pulled = self.pulled.clone();
        job::open(&self.navigation, job, move |_| pulled());
    }
}

fn small(text: &str, class: &str) -> gtk::Label {
    gtk::Label::builder()
        .label(text)
        .ellipsize(pango::EllipsizeMode::End)
        .css_classes(["caption", class])
        .build()
}
