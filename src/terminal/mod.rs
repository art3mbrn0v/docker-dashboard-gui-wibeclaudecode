//! The Terminal section: a shell, and an assistant that explains `docker` commands while they
//! are typed. It only reads the line at the cursor and types what is chosen; pressing Enter
//! is always up to the user.

mod advice;
mod explain;
mod line;
mod look;
mod manual;
mod offers;
mod page;
mod panel;
mod recipes;
mod shell;
mod warnings;

pub use page::TerminalPage;
