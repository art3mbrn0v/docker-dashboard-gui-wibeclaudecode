//! The main window: sections on the left, the open section on the right.

use std::cell::Cell;
use std::path::Path;
use std::rc::Rc;

use adw::gtk::{self, gio, glib};
use adw::prelude::*;

use crate::builder::Builder;
use crate::help_page;
use crate::lists::{self, Section};
use crate::schedule::{Clock, SchedulePage};
use crate::settings::protection::Protection;
use crate::settings::{Settings, SettingsPage};
use crate::shared_folder::SharedFolder;
use crate::statistics::Statistics;
use crate::terminal::TerminalPage;
use crate::ui::{line, on, output, stack_of};
use crate::watch::{Incident, Watcher};

const TERMINAL: &str = "Terminal";
const REFRESH_KEYS: [&str; 2] = ["F5", "<Control>r"];

/// One entry of the sidebar with its content.
struct Page {
    title: &'static str,
    icon: &'static str,
    view: gtk::Widget,
    /// Runs when the page opens and when the user wants fresh data.
    refresh: Box<dyn Fn()>,
}

impl Page {
    fn new(
        title: &'static str,
        icon: &'static str,
        view: &impl IsA<gtk::Widget>,
        refresh: impl Fn() + 'static,
    ) -> Self {
        Self {
            title,
            icon,
            view: view.clone().upcast(),
            refresh: Box::new(refresh),
        }
    }

    fn section(section: &Rc<Section>) -> Self {
        let again = section.clone();
        Self::new(section.title, section.icon, &section.view, move || {
            again.refresh();
        })
    }
}

struct MainWindow {
    window: glib::WeakRef<adw::ApplicationWindow>,
    pages: Vec<Page>,
    current: Cell<usize>,
    stack: gtk::Stack,
    content: adw::NavigationPage,
    split: adw::NavigationSplitView,
    builder: Rc<Builder>,
    terminal: Rc<TerminalPage>,
    watcher: Rc<Watcher>,
}

/// `config_dir` is where the program keeps its own files, normally `~/.config`.
/// `program` is what the timers of the schedule start, normally this program.
/// `notify` is called for every new incident with a container.
pub fn build(
    app: &adw::Application,
    config_dir: &Path,
    program: &Path,
    notify: impl Fn(&adw::ApplicationWindow, &Incident) + 'static,
) -> adw::ApplicationWindow {
    use_own_icons();
    let settings = Settings::load(config_dir);
    let protection = Rc::new(Protection::load(config_dir));
    let watcher = Watcher::new();
    let clock = Clock::new(config_dir, program);
    let schedule = SchedulePage::new(config_dir.to_owned(), clock);
    let containers = lists::containers(protection.clone(), watcher.clone(), {
        let (protection, schedule) = (protection.clone(), schedule.clone());
        move |old, new| {
            protection.rename(old, new)?;
            schedule.renamed(old, new)
        }
    });
    let builder = Builder::new(protection.clone(), settings.clone());
    let terminal = TerminalPage::new(protection);
    let shared = SharedFolder::new(settings.clone());
    let top = [
        statistics_page(),
        Page::section(&lists::images(settings.clone())),
        Page::section(&containers),
        Page::section(&lists::volumes()),
        Page::section(&lists::networks()),
        Page::new("Builder", "document-edit-symbolic", &builder.view, {
            let builder = builder.clone();
            move || builder.refresh()
        }),
        Page::new(TERMINAL, "utilities-terminal-symbolic", &terminal.view, {
            let terminal = terminal.clone();
            move || terminal.open()
        }),
        Page::new("Schedule", "alarm-symbolic", &schedule.view.clone(), {
            move || schedule.refresh()
        }),
    ];
    let bottom = [
        settings_page(settings.clone(), shared.clone()),
        // Help has nothing to load.
        Page::new("Help", "help-browser-symbolic", &help_page::build(), || {}),
    ];
    // Lines separate the top, the bottom and Exit.
    let lines = [top.len(), top.len() + bottom.len()];
    let pages: Vec<Page> = top.into_iter().chain(bottom).collect();

    let list = gtk::ListBox::builder()
        .css_classes(["navigation-sidebar"])
        .build();
    let stack = gtk::Stack::new();
    for page in &pages {
        let row = sidebar_row(page.icon, page.title);
        if page.title == containers.title {
            row.append(&watcher.badge);
        }
        list.append(&row);
        stack.add_named(&page.view, Some(page.title));
    }
    let exit = exit_row();
    list.append(&exit);
    draw_lines_before(&list, lines);

    // Incidents are above every section, not only above the containers.
    let body = stack_of(0);
    body.append(&shared.banner);
    body.append(&watcher.bar.widget);
    body.append(&stack);
    let content = pane(pages[0].title, &content_bar(&terminal.toggle), &body);
    let split = adw::NavigationSplitView::builder()
        .sidebar(&pane("Docker Services", &adw::HeaderBar::new(), &list))
        .content(&content)
        .min_sidebar_width(200.0)
        .max_sidebar_width(240.0)
        .build();
    let window = adw::ApplicationWindow::builder()
        .application(app)
        .title("Docker Services")
        .default_width(1440)
        .default_height(720)
        .width_request(360)
        .height_request(300)
        .content(&split)
        .build();
    window.add_breakpoint(two_pages_when_narrow(&split));

    let notify = {
        let window = window.downgrade();
        Rc::new(move |incident: &Incident| {
            let wanted = settings.get().notifications;
            if let Some(window) = window.upgrade().filter(|_| wanted) {
                notify(&window, incident);
            }
        })
    };
    let about_folder = notify.clone();
    shared.start(move |text| about_folder(&Incident::about("Shared folder", text)));
    watcher.start(&containers, move |incident| notify(incident));
    let main = Rc::new(MainWindow {
        window: window.downgrade(),
        pages,
        current: Cell::new(0),
        stack,
        content,
        split,
        builder,
        terminal,
        watcher,
    });
    window.add_action_entries(main.actions());
    window.connect_close_request({
        let main = main.clone();
        move |_| main.close_requested()
    });
    list.connect_row_selected({
        let main = main.clone();
        move |_, row| main.open(row)
    });
    list.connect_row_activated(move |_, row| main.activated(*row == exit));
    list.select_row(list.row_at_index(0).as_ref());
    window
}

impl MainWindow {
    /// Opening a section always shows fresh data.
    fn open(&self, row: Option<&gtk::ListBoxRow>) {
        let index = row.and_then(|r| usize::try_from(r.index()).ok());
        let Some((index, page)) = index.and_then(|i| Some((i, self.pages.get(i)?))) else {
            return;
        };
        self.current.set(index);
        (page.refresh)();
        self.stack.set_visible_child_name(page.title);
        self.content.set_title(page.title);
        self.leave_keys_to_terminal(page.title == TERMINAL);
    }

    /// In a shell Ctrl+R searches in the history, and there is nothing to refresh.
    fn leave_keys_to_terminal(&self, is_terminal: bool) {
        self.terminal.toggle.set_visible(is_terminal);
        let Some(window) = self.window.upgrade() else {
            return;
        };
        if let Some(app) = window.application() {
            let keys: &[&str] = if is_terminal { &[] } else { &REFRESH_KEYS };
            app.set_accels_for_action("win.refresh", keys);
        }
        let refresh = window.lookup_action("refresh");
        if let Some(refresh) = refresh.and_downcast::<gio::SimpleAction>() {
            refresh.set_enabled(!is_terminal);
        }
    }

    /// In a narrow window a click also has to open the second page, even if the row was
    /// selected before.
    fn activated(&self, is_exit: bool) {
        if !is_exit {
            self.split.set_show_content(true);
            // Not when the row is only selected: the arrow keys have to get past it.
            if self.pages[self.current.get()].title == TERMINAL {
                self.terminal.focus();
            }
        } else if let Some(window) = self.window.upgrade() {
            window.close();
        }
    }

    fn actions(self: &Rc<Self>) -> [gio::ActionEntry<adw::ApplicationWindow>; 3] {
        let refresh = on(self, |main, _: &adw::ApplicationWindow| {
            (main.pages[main.current.get()].refresh)();
        });
        let quit = on(self, |main, _: &adw::ApplicationWindow| main.quit());
        let builder = self.builder.clone();
        [
            gio::ActionEntry::builder("refresh")
                .activate(move |window, _, _| refresh(window))
                .build(),
            // Opens a file in the Builder.
            gio::ActionEntry::builder("open-file")
                .parameter_type(Some(glib::VariantTy::STRING))
                .activate(move |_, _, path| {
                    if let Some(path) = path.and_then(glib::Variant::str) {
                        builder.open(Path::new(path));
                    }
                })
                .build(),
            // Closes without questions, when the system asks the program to end.
            gio::ActionEntry::builder("quit-now")
                .activate(move |window, _, _| quit(window))
                .build(),
        ]
    }

    fn close_requested(self: &Rc<Self>) -> glib::Propagation {
        if !self.builder.is_modified() && !self.terminal.is_busy() {
            self.end_commands();
            return glib::Propagation::Proceed;
        }
        let main = self.clone();
        glib::spawn_future_local(async move {
            if main.builder.may_discard().await && main.terminal.may_end().await {
                main.quit();
            }
        });
        glib::Propagation::Stop
    }

    fn quit(&self) {
        self.end_commands();
        if let Some(window) = self.window.upgrade() {
            window.destroy();
        }
    }

    /// Nothing that the window has started may outlive it.
    fn end_commands(&self) {
        self.watcher.stop();
        output::end_all();
    }
}

fn statistics_page() -> Page {
    let statistics = Statistics::new();
    let icon = "power-profile-performance-symbolic";
    Page::new("Statistics", icon, &statistics.view.clone(), move || {
        statistics.refresh();
    })
}

fn settings_page(settings: Rc<Settings>, shared: Rc<SharedFolder>) -> Page {
    let page = SettingsPage::new(settings, shared);
    let icon = "applications-system-symbolic";
    Page::new("Settings", icon, &page.view.clone(), move || page.refresh())
}

fn sidebar_row(icon: &str, title: &str) -> gtk::Box {
    let row = line(12);
    row.append(&gtk::Image::from_icon_name(icon));
    row.append(&gtk::Label::new(Some(title)));
    row
}

/// Older icon themes lack many symbolic icons and put coloured ones in their place. This
/// changes the icons of this program only.
fn use_own_icons() {
    if let Some(settings) = gtk::Settings::default() {
        settings.set_gtk_icon_theme_name(Some("Adwaita"));
    }
}

fn content_bar(assistant: &gtk::ToggleButton) -> adw::HeaderBar {
    let refresh = gtk::Button::builder()
        .icon_name("view-refresh-symbolic")
        .tooltip_text("Refresh (F5)")
        .action_name("win.refresh")
        .build();
    let bar = adw::HeaderBar::new();
    bar.pack_start(&refresh);
    bar.pack_end(assistant);
    bar
}

fn draw_lines_before(list: &gtk::ListBox, rows: [usize; 2]) {
    list.set_header_func(move |row, _| {
        let has_line = usize::try_from(row.index()).is_ok_and(|index| rows.contains(&index));
        let line = gtk::Separator::new(gtk::Orientation::Horizontal);
        row.set_header(has_line.then_some(&line));
    });
}

/// Not selectable: moving through the list with the arrow keys must not close the window.
fn exit_row() -> gtk::ListBoxRow {
    gtk::ListBoxRow::builder()
        .selectable(false)
        .child(&sidebar_row("application-exit-symbolic", "Exit"))
        .build()
}

/// One half of the window with its own header bar.
fn pane(title: &str, bar: &adw::HeaderBar, child: &impl IsA<gtk::Widget>) -> adw::NavigationPage {
    let view = adw::ToolbarView::builder().content(child).build();
    view.add_top_bar(bar);
    adw::NavigationPage::new(&view, title)
}

/// On a narrow window the two halves turn into two pages.
fn two_pages_when_narrow(split: &adw::NavigationSplitView) -> adw::Breakpoint {
    let narrow = adw::Breakpoint::new(adw::BreakpointCondition::new_length(
        adw::BreakpointConditionLengthType::MaxWidth,
        600.0,
        adw::LengthUnit::Sp,
    ));
    narrow.add_setter(split, "collapsed", Some(&true.to_value()));
    narrow
}
