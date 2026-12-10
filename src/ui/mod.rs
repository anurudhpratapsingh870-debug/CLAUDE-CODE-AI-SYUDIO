#[cfg(feature = "desktop-gui")]
pub mod icons;
#[cfg(feature = "desktop-gui")]
pub mod ide_app;
#[cfg(feature = "desktop-gui")]
pub mod layout;
#[cfg(feature = "desktop-gui")]
pub mod theme;
pub mod webview_host;
#[cfg(feature = "desktop-gui")]
pub mod blitz_engine;

#[cfg(feature = "desktop-gui")]
mod customize_view;
#[cfg(feature = "desktop-gui")]
mod drawer_view;
#[cfg(feature = "desktop-gui")]
mod markdown_view;
#[cfg(feature = "desktop-gui")]
mod workflows_view;
