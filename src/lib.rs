#[cfg(feature = "iced-ui")]
pub mod app;
pub mod decode;
pub mod encode;
#[cfg(feature = "iced-ui")]
pub mod ui;

#[cfg(feature = "iced-ui")]
pub use app::App;
