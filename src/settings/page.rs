//! The Settings page: groups one under another, the page scrolls.

use std::rc::Rc;

use adw::gtk::{self, gio, glib};
use adw::prelude::*;

use super::{Settings, Theme, Values, registry_dialog};
use crate::docker::registry::{self, Registry};
use crate::docker::{build_cache, units};
use crate::shared_folder::SharedFolder;
use crate::ui::message_bar::MessageBar;
use crate::ui::table::{self, Column, Table};
use crate::ui::{ask, icon_button, line, margins, on, on_async, stack_of, wide_page};

const THEMES: &[(Theme, &str)] = &[
    (Theme::System, "Follow the System"),
    (Theme::Light, "Light"),
    (Theme::Dark, "Dark"),
];

pub struct SettingsPage {
    pub view: gtk::Box,
    settings: Rc<Settings>,
    shared: Rc<SharedFolder>,
    registries: gio::ListStore,
    cache: adw::ActionRow,
    clear_cache: gtk::Button,
    bar: MessageBar,
}

impl SettingsPage {
    pub fn new(settings: Rc<Settings>, shared: Rc<SharedFolder>) -> Rc<Self> {
        let clear_cache = gtk::Button::builder()
            .label("Clear…")
            .tooltip_text("Clear the build cache")
            .valign(gtk::Align::Center)
            .sensitive(false)
            .css_classes(["destructive-action"])
            .build();
        let cache = adw::ActionRow::builder()
            .title("Build Cache")
            .subtitle("Measuring…")
            .build();
        cache.add_suffix(&clear_cache);
        let page = Rc::new(Self {
            view: stack_of(0),
            settings,
            shared,
            registries: table::rows(),
            cache,
            clear_cache,
            bar: MessageBar::new(gtk::RevealerTransitionType::SlideUp),
        });
        let groups = margins(stack_of(24), 24, 12);
        groups.append(&page.registry_group());
        groups.append(&page.disk_group());
        groups.append(page.shared.group());
        groups.append(&page.appearance_group());
        groups.append(&page.notification_group());
        groups.append(&page.limit_group());
        page.view.append(&wide_page(&groups));
        page.view.append(&page.bar.widget);
        page.bar.on_dismiss(on(&page, |page, _| page.bar.show(&[])));
        page.clear_cache
            .connect_clicked(on_async(&page, Self::clear_cache));
        if let Some(problem) = page.settings.problem() {
            page.fail(problem);
        }
        page
    }

    /// Reads everything again; it may have changed in the terminal.
    pub fn refresh(self: &Rc<Self>) {
        self.refresh_registries();
        self.shared.refresh();
        let page = self.clone();
        glib::spawn_future_local(async move { page.measure_cache("").await });
    }

    /// `before` is put in front of the size, for example what was just freed.
    async fn measure_cache(&self, before: &str) {
        let (text, clearable) = match build_cache::size().await {
            Ok(size) if units::size_in_bytes(&size) == 0.0 => ("Empty".to_owned(), false),
            Ok(size) => (format!("{size} on the disk"), true),
            Err(problem) => (format!("The size is unknown. {problem}"), true),
        };
        self.cache
            .set_subtitle(&glib::markup_escape_text(&format!("{before}{text}")));
        self.clear_cache.set_sensitive(clearable);
    }

    async fn clear_cache(self: Rc<Self>) {
        let body = "Images, containers and volumes stay. The next build of every image will \
                    take longer, because nothing can be reused.";
        if !ask::confirm(&self.view, "Clear the build cache?", body, "Clear").await {
            return;
        }
        self.bar.show(&[]); // the failure of an earlier attempt
        self.clear_cache.set_sensitive(false);
        self.cache.set_subtitle("Clearing…");
        let freed = match build_cache::clear().await {
            Ok(size) => format!("Freed {size}. "),
            Err(problem) => {
                self.fail(&format!("Cannot clear the build cache. {problem}"));
                String::new()
            }
        };
        self.measure_cache(&freed).await;
    }

    fn refresh_registries(self: &Rc<Self>) {
        let page = self.clone();
        glib::spawn_future_local(async move {
            let saved = page.settings.get().registries.clone();
            let answer = registry::list(saved).await;
            let rows: Vec<_> = answer.rows.into_iter().map(table::row).collect();
            page.registries.splice(0, page.registries.n_items(), &rows);
            if let Some(problem) = answer.problem {
                page.fail(&problem);
            }
        });
    }

    fn fail(&self, problem: &str) {
        self.bar.show(&[problem.to_owned()]);
    }

    fn change(&self, change: impl FnOnce(&mut Values)) {
        if let Err(problem) = self.settings.update(change) {
            self.fail(&problem);
        }
    }

    /// Asks for a new registry, or for the password of a known one.
    fn open_dialog(self: &Rc<Self>, known: Option<Registry>) {
        let taken = self.registries.iter::<glib::BoxedAnyObject>().flatten();
        let taken = taken
            .map(|r| r.borrow::<Registry>().address.clone())
            .collect();
        let page = self.clone();
        registry_dialog::open(&self.view, known, taken, move |new| {
            if let Some(new) = new {
                page.settings.update(|v| v.registries.push(new))?;
            }
            page.refresh_registries();
            Ok(())
        });
    }

    async fn sign_out(self: Rc<Self>, address: String) {
        if let Err(problem) = registry::sign_out(&address).await {
            self.fail(&format!("Cannot sign out of {address}. {problem}"));
        }
        self.refresh_registries();
    }

    async fn remove(self: Rc<Self>, registry: Registry) {
        let address = registry.address;
        if registry.signed_in {
            let heading = format!("Remove {address}?");
            let body = "You will also be signed out of it, here and in the terminal.";
            if !ask::confirm(&self.view, &heading, body, "Remove").await {
                return;
            }
            // Otherwise it would come back as signed in from the terminal.
            if let Err(problem) = registry::sign_out(&address).await {
                self.fail(&format!("Cannot sign out of {address}. {problem}"));
                return;
            }
        }
        self.change(|v| v.registries.retain(|r| r.address != address));
        self.refresh_registries();
    }

    fn registry_group(self: &Rc<Self>) -> adw::PreferencesGroup {
        let content = adw::ButtonContent::builder()
            .icon_name("list-add-symbolic")
            .label("Add…")
            .build();
        let add = gtk::Button::builder()
            .child(&content)
            .tooltip_text("Add a registry")
            .css_classes(["flat"])
            .build();
        add.connect_clicked(on(self, |page, _| page.open_dialog(None)));
        let group = adw::PreferencesGroup::builder()
            .title("Image Registries")
            .description(
                "Where images come from. Signing in is shared with docker in the terminal.",
            )
            .header_suffix(&add)
            .build();
        group.add(&self.registry_table().widget);
        group
    }

    fn registry_table(self: &Rc<Self>) -> Table {
        let page = Rc::downgrade(self);
        let columns = vec![
            // Docker Hub stays on top.
            Column::new("Registry", |r: &Registry| r.address.clone())
                .sorted_by(|a, b| (!a.is_hub(), &a.address).cmp(&(!b.is_hub(), &b.address))),
            Column::new("Description", |r: &Registry| r.description.clone()).wide(),
            Column::new("Access", |r: &Registry| match (r.signed_in, &r.user) {
                (false, _) => "Not signed in".to_owned(),
                (true, user) if user.is_empty() => "Signed in".to_owned(),
                (true, user) => format!("Signed in as {user}"),
            })
            .styled(|r| if r.signed_in { "success" } else { "dim-label" }),
            Column::widgets("Actions", move |r: &Registry| match page.upgrade() {
                Some(page) => page.registry_buttons(r),
                None => gtk::Box::default().upcast(),
            }),
        ];
        let table = table::build_over(self.registries.clone(), columns);
        // As tall as its rows: the page scrolls, not the table.
        let widget = &table.widget;
        widget.set_vexpand(false);
        widget.set_policy(gtk::PolicyType::Automatic, gtk::PolicyType::Never);
        widget.add_css_class("card");
        widget.set_overflow(gtk::Overflow::Hidden);
        table
    }

    fn registry_buttons(self: &Rc<Self>, registry: &Registry) -> gtk::Widget {
        let cell = line(6);
        cell.set_width_request(130);
        let address = registry.address.clone();
        let (label, tooltip) = if registry.signed_in {
            ("Sign Out", format!("Sign out of {address}"))
        } else {
            ("Sign In…", format!("Sign in to {address}"))
        };
        let sign = gtk::Button::builder()
            .label(label)
            .tooltip_text(tooltip)
            .css_classes(["flat"])
            .build();
        let row = registry.clone();
        sign.connect_clicked(on(self, move |page, _| {
            if row.signed_in {
                glib::spawn_future_local(page.clone().sign_out(row.address.clone()));
            } else {
                page.open_dialog(Some(row.clone()));
            }
        }));
        cell.append(&sign);
        if !registry.is_hub() {
            let remove = icon_button("user-trash-symbolic", &format!("Remove {address}"));
            let row = registry.clone();
            remove.connect_clicked(on_async(self, move |page| page.remove(row.clone())));
            cell.append(&remove);
        }
        cell.upcast()
    }

    fn disk_group(&self) -> adw::PreferencesGroup {
        let group = adw::PreferencesGroup::builder()
            .title("Disk Space")
            .description("Docker keeps parts of earlier builds to build images faster")
            .build();
        group.add(&self.cache);
        group
    }

    fn appearance_group(self: &Rc<Self>) -> adw::PreferencesGroup {
        let titles: Vec<&str> = THEMES.iter().map(|(_, title)| *title).collect();
        let now = self.settings.get().theme;
        let row = adw::ComboRow::builder()
            .title("Theme")
            .model(&gtk::StringList::new(&titles))
            .selected(
                THEMES
                    .iter()
                    .position(|(theme, _)| *theme == now)
                    .unwrap_or(0) as u32,
            )
            .build();
        row.connect_selected_notify(on(self, |page, row: &adw::ComboRow| {
            if let Some((theme, _)) = THEMES.get(row.selected() as usize) {
                page.change(|v| v.theme = *theme);
            }
        }));
        let group = adw::PreferencesGroup::builder().title("Appearance").build();
        group.add(&row);
        group
    }

    fn notification_group(self: &Rc<Self>) -> adw::PreferencesGroup {
        let switch = adw::SwitchRow::builder()
            .title("Notify About Failures")
            .subtitle("When a container fails and this window is not in front")
            .active(self.settings.get().notifications)
            .build();
        switch.connect_active_notify(on(self, |page, switch: &adw::SwitchRow| {
            page.change(|v| v.notifications = switch.is_active());
        }));
        let group = adw::PreferencesGroup::builder()
            .title("Notifications")
            .build();
        group.add(&switch);
        group
    }

    fn limit_group(self: &Rc<Self>) -> adw::PreferencesGroup {
        let values = self.settings.get();
        let group = adw::PreferencesGroup::builder()
            .title("Waiting for Docker")
            .description("Seconds until the window gives up and shows an error")
            .build();
        group.add(&self.limit_row(
            "Lists",
            "Images, containers, names of volumes, signing in",
            (values.quick_limit, 300.0),
            |v, seconds| v.quick_limit = seconds,
        ));
        group.add(&self.limit_row(
            "Long Work",
            "Measuring volumes; starting, stopping and deleting containers",
            (values.slow_limit, 3600.0),
            |v, seconds| v.slow_limit = seconds,
        ));
        group
    }

    fn limit_row(
        self: &Rc<Self>,
        title: &str,
        subtitle: &str,
        (value, most): (u32, f64),
        set: fn(&mut Values, u32),
    ) -> adw::SpinRow {
        let row = adw::SpinRow::with_range(5.0, most, 5.0);
        row.set_title(title);
        row.set_subtitle(subtitle);
        row.set_value(f64::from(value));
        row.connect_value_notify(on(self, move |page, row: &adw::SpinRow| {
            page.change(|v| set(v, row.value() as u32));
        }));
        row
    }
}
