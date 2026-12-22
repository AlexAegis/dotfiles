#[cfg(feature = "desktop")]
mod app;
mod board;
mod buttons;
mod client;
#[cfg(feature = "desktop")]
mod feed;
mod gestures;
#[cfg(any(test, all(feature = "desktop", feature = "devtools")))]
mod scenes;
#[cfg(all(test, feature = "desktop"))]
mod test_window;
mod theme;
mod view;

#[cfg(all(feature = "desktop", feature = "devtools"))]
pub use app::headless;
#[cfg(feature = "desktop")]
pub use app::{APP_ID, TITLE, run};
pub use board::{Board, Item, Page};
pub use client::Client;
pub use view::queue;
