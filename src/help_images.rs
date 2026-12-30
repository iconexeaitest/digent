//! Screenshots shown on the Help page. Made by tests/e2e/shots.mjs from the running app.

macro_rules! images {
    ($($name:literal),* $(,)?) => {
        pub fn get(name: &str) -> Option<&'static [u8]> {
            match name {
                $($name => Some(include_bytes!(concat!("../ui/help/", $name))),)*
                _ => None,
            }
        }
    };
}

images!(
    "approve.webp",
    "ask.webp",
    "audit.webp",
    "checks.webp",
    "dashboard.webp",
    "draft.webp",
    "review.webp",
    "users.webp",
    "wizard.webp",
    "categories.webp",
    "filter-cell.webp",
    "youtube-add.webp",
);
