//! A sortable table over plain Rust values.

use std::cmp::Ordering;
use std::rc::Rc;

use adw::gtk::{self, gio, glib, pango};
use adw::prelude::*;

type Order<T> = Rc<dyn Fn(&T, &T) -> Ordering>;

enum Content<T> {
    Text {
        text: Rc<dyn Fn(&T) -> String>,
        css: fn(&T) -> &'static str,
    },
    /// A new widget is made every time a row appears or changes.
    Widget(Box<dyn Fn(&T) -> gtk::Widget>),
}

pub struct Column<T> {
    title: &'static str,
    content: Content<T>,
    order: Option<Order<T>>,
    expand: bool,
}

impl<T: 'static> Column<T> {
    /// A column sorted by the text it shows, ignoring case.
    pub fn new(title: &'static str, text: impl Fn(&T) -> String + 'static) -> Self {
        let text = Rc::new(text);
        let key = text.clone();
        Self {
            title,
            content: Content::Text { text, css: |_| "" },
            order: Some(Rc::new(move |a, b| {
                key(a).to_lowercase().cmp(&key(b).to_lowercase())
            })),
            expand: false,
        }
    }

    /// A column of widgets, for example buttons. It cannot be sorted.
    pub fn widgets(title: &'static str, make: impl Fn(&T) -> gtk::Widget + 'static) -> Self {
        Self {
            title,
            content: Content::Widget(Box::new(make)),
            order: None,
            expand: false,
        }
    }

    pub fn sorted_by(mut self, order: impl Fn(&T, &T) -> Ordering + 'static) -> Self {
        self.order = Some(Rc::new(order));
        self
    }

    /// CSS class of a cell, chosen by its row.
    pub fn styled(mut self, new: fn(&T) -> &'static str) -> Self {
        if let Content::Text { css, .. } = &mut self.content {
            *css = new;
        }
        self
    }

    /// Takes the free width of the window.
    pub fn wide(mut self) -> Self {
        self.expand = true;
        self
    }

    fn build(self, hover: Option<&Hover<T>>) -> gtk::ColumnViewColumn {
        let factory = match self.content {
            Content::Text { text, css } => text_factory(text, css),
            Content::Widget(make) => widget_factory(make),
        };
        if let Some(hover) = hover {
            report_hover(&factory, hover.clone());
        }
        let column = gtk::ColumnViewColumn::builder()
            .title(self.title)
            .factory(&factory)
            .resizable(true)
            .expand(self.expand)
            .build();
        if let Some(order) = self.order {
            column.set_sorter(Some(&gtk::CustomSorter::new(move |a, b| {
                with_row(a, |a: &T| with_row(b, |b: &T| order(a, b))).into()
            })));
        }
        column
    }
}

fn text_factory<T: 'static>(
    text: Rc<dyn Fn(&T) -> String>,
    css: fn(&T) -> &'static str,
) -> gtk::SignalListItemFactory {
    let factory = gtk::SignalListItemFactory::new();
    factory.connect_setup(|_, item| {
        let label = gtk::Label::builder()
            .xalign(0.0)
            .ellipsize(pango::EllipsizeMode::End)
            .width_chars(6)
            .build();
        list_item(item).set_child(Some(&label));
    });
    factory.connect_bind(move |_, item| {
        let item = list_item(item);
        let (Some(row), Some(label)) = (item.item(), item.child().and_downcast::<gtk::Label>())
        else {
            return;
        };
        with_row(&row, |row: &T| {
            let value = text(row);
            label.set_label(&value);
            // The full text stays reachable when the column is too narrow for it.
            label.set_tooltip_text((!value.is_empty()).then_some(value.as_str()));
            // Cells are reused, so the classes of the previous row are replaced.
            match css(row) {
                "" => label.set_css_classes(&[]),
                class => label.set_css_classes(&[class]),
            }
        });
    });
    factory
}

/// Watches whole cells, not only the text in them. Runs after the factory's own bind,
/// because the cell is reachable only through its content.
fn report_hover<T: 'static>(factory: &gtk::SignalListItemFactory, hover: Hover<T>) {
    const NAME: &str = "row-hover";
    factory.connect_bind(move |_, item| {
        let item = list_item(item);
        let Some(cell) = item.child().and_then(|child| child.parent()) else {
            return;
        };
        let controllers = cell.observe_controllers();
        let watched = controllers
            .iter::<glib::Object>()
            .flatten()
            .filter_map(|c| c.downcast::<gtk::EventController>().ok())
            .any(|c| c.name().as_deref() == Some(NAME));
        if watched {
            return;
        }
        // Cells are reused for other rows, so the row is looked up on every event.
        let (item, enter) = (item.downgrade(), hover.clone());
        let pointed = move || {
            if let Some(row) = item.upgrade().and_then(|item| item.item()) {
                with_row(&row, |row: &T| enter(Some(row)));
            }
        };
        let motion = gtk::EventControllerMotion::new();
        motion.set_name(Some(NAME));
        motion.connect_motion({
            let pointed = pointed.clone();
            move |_, _, _| pointed()
        });
        motion.connect_enter(move |_, _, _| pointed());
        let leave = hover.clone();
        motion.connect_leave(move |_| leave(None));
        cell.add_controller(motion);
    });
}

fn widget_factory<T: 'static>(make: Box<dyn Fn(&T) -> gtk::Widget>) -> gtk::SignalListItemFactory {
    let factory = gtk::SignalListItemFactory::new();
    factory.connect_bind(move |_, item| {
        let item = list_item(item);
        if let Some(row) = item.item() {
            item.set_child(Some(&with_row(&row, &make)));
        }
    });
    factory.connect_unbind(|_, item| list_item(item).set_child(None::<&gtk::Widget>));
    factory
}

/// A table and its rows, wrapped with [`row`].
pub struct Table {
    pub widget: gtk::ScrolledWindow,
    pub rows: gio::ListStore,
}

/// Called with the row under the pointer, or with nothing when the pointer leaves it.
type Hover<T> = Rc<dyn Fn(Option<&T>)>;

/// An empty list of rows for a table.
pub fn rows() -> gio::ListStore {
    gio::ListStore::new::<glib::BoxedAnyObject>()
}

/// Builds the table; the first column is the initial sort order.
pub fn build<T: 'static>(columns: Vec<Column<T>>) -> Table {
    build_over(rows(), columns)
}

/// Like [`build`] for rows that are kept somewhere already.
pub fn build_over<T: 'static>(rows: gio::ListStore, columns: Vec<Column<T>>) -> Table {
    build_table(rows, columns, None)
}

/// Like [`build`], and tells which row the pointer is on.
pub fn build_with_hover<T: 'static>(
    columns: Vec<Column<T>>,
    hover: impl Fn(Option<&T>) + 'static,
) -> Table {
    build_table(rows(), columns, Some(&(Rc::new(hover) as Hover<T>)))
}

fn build_table<T: 'static>(
    rows: gio::ListStore,
    columns: Vec<Column<T>>,
    hover: Option<&Hover<T>>,
) -> Table {
    let view = gtk::ColumnView::builder()
        .show_row_separators(true)
        .css_classes(["data-table"])
        .build();
    for column in columns {
        view.append_column(&column.build(hover));
    }
    let first = view.columns().item(0).and_downcast();
    view.sort_by_column(first.as_ref(), gtk::SortType::Ascending);

    let sorted = gtk::SortListModel::new(Some(rows.clone()), view.sorter());
    // Nothing is selected until the user clicks a row.
    let selection = gtk::SingleSelection::builder()
        .autoselect(false)
        .can_unselect(true)
        .model(&sorted)
        .build();
    view.set_model(Some(&selection));
    let widget = gtk::ScrolledWindow::builder()
        .child(&view)
        .vexpand(true)
        .build();
    Table { widget, rows }
}

pub fn row<T: 'static>(value: T) -> glib::BoxedAnyObject {
    glib::BoxedAnyObject::new(value)
}

/// Whether two rows hold equal values.
pub fn same<T: PartialEq + 'static>(a: &glib::BoxedAnyObject, b: &glib::BoxedAnyObject) -> bool {
    *a.borrow::<T>() == *b.borrow::<T>()
}

fn list_item(object: &glib::Object) -> &gtk::ListItem {
    object
        .downcast_ref()
        .expect("a column factory only handles list items")
}

fn with_row<T: 'static, R>(object: &glib::Object, f: impl FnOnce(&T) -> R) -> R {
    let boxed: &glib::BoxedAnyObject = object
        .downcast_ref()
        .expect("table stores only hold boxed rows");
    f(&boxed.borrow::<T>())
}
