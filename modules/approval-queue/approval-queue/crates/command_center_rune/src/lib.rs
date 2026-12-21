#[cfg(feature = "desktop")]
mod app;
mod board;
#[cfg(feature = "desktop")]
mod feed;
#[cfg(all(test, feature = "desktop"))]
mod test_window;
mod theme;
mod view;

#[cfg(feature = "desktop")]
pub use app::run;
pub use board::{Board, Item, Page};
pub use view::queue;
