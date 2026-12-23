//! Moves what an installation stored under the application's former ID.
//!
//! Wazzup was `io.github.balthier82.Wazzup` until its repository moved to the meserico
//! organization. Settings, the `WhatsApp` login, the passcode and logs live in folders named after
//! the ID, so they move to the new names before anything opens them.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use gtk::glib::prelude::*;
use gtk::{gio, glib};

use crate::config::APP_ID;

pub const FORMER_ID: &str = "io.github.balthier82.Wazzup";

/// Runs before the engine and the log start. Returns quietly when there is nothing to move.
pub fn move_former_data() {
    let pending: Vec<(PathBuf, PathBuf)> = base_folders()
        .into_iter()
        .map(|base| (base.join(FORMER_ID), base.join(APP_ID)))
        .filter(|(former, _)| former.is_dir())
        .collect();
    let former_autostart = glib::user_config_dir()
        .join("autostart")
        .join(format!("{FORMER_ID}.desktop"));
    if pending.is_empty() && !former_autostart.exists() {
        return;
    }
    // Chromium must not have the profile open while it moves.
    if !close_former_instances() {
        eprintln!("wazzup: the previous version is still running, its data stays in place for now");
        return;
    }
    for (former, current) in pending {
        match move_folder(&former, &current) {
            Ok(Moved::Renamed) => eprintln!(
                "wazzup: moved {} to {}",
                former.display(),
                current.display()
            ),
            Ok(Moved::KeptBoth) => eprintln!(
                "wazzup: {} already exists, {} is left as it is",
                current.display(),
                former.display()
            ),
            Err(error) => eprintln!("wazzup: cannot move {}: {error}", former.display()),
        }
    }
    // The current entry is written again at start when launch at login is on.
    if let Err(error) = std::fs::remove_file(&former_autostart)
        && error.kind() != std::io::ErrorKind::NotFound
    {
        eprintln!("wazzup: cannot remove the former login entry: {error}");
    }
}

fn base_folders() -> Vec<PathBuf> {
    vec![
        glib::user_config_dir(),
        glib::user_data_dir(),
        glib::user_state_dir(),
        glib::user_cache_dir(),
    ]
}

#[derive(Debug, PartialEq, Eq)]
pub enum Moved {
    Renamed,
    KeptBoth,
}

/// Renames `former` to `current`, unless `current` already holds something: then both stay, since
/// mixing two installations could lose either one.
pub fn move_folder(former: &Path, current: &Path) -> std::io::Result<Moved> {
    if current.exists() {
        return Ok(Moved::KeptBoth);
    }
    if let Some(parent) = current.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::rename(former, current)?;
    Ok(Moved::Renamed)
}

/// Asks every running instance of the former ID, profiles included, to quit, and waits for them.
fn close_former_instances() -> bool {
    let Ok(bus) = gio::bus_get_sync(gio::BusType::Session, None::<&gio::Cancellable>) else {
        return true;
    };
    let running = || former_names(&bus);
    let names = running();
    if names.is_empty() {
        return true;
    }
    let object = format!("/{}", FORMER_ID.replace('.', "/"));
    for name in &names {
        let quit = glib::Variant::tuple_from_iter([
            "quit".to_variant(),
            glib::Variant::array_from_iter_with_type(
                glib::VariantTy::VARIANT,
                Vec::<glib::Variant>::new(),
            ),
            glib::VariantDict::new(None).end(),
        ]);
        let _ = bus.call_sync(
            Some(name),
            &object,
            "org.gtk.Actions",
            "Activate",
            Some(&quit),
            None,
            gio::DBusCallFlags::NONE,
            5000,
            None::<&gio::Cancellable>,
        );
    }
    let deadline = Instant::now() + Duration::from_secs(15);
    while Instant::now() < deadline {
        if running().is_empty() {
            // Chromium's helper processes may need a moment after the bus name goes.
            std::thread::sleep(Duration::from_secs(1));
            return true;
        }
        std::thread::sleep(Duration::from_millis(200));
    }
    false
}

fn former_names(bus: &gio::DBusConnection) -> Vec<String> {
    let reply = bus.call_sync(
        Some("org.freedesktop.DBus"),
        "/org/freedesktop/DBus",
        "org.freedesktop.DBus",
        "ListNames",
        None,
        Some(glib::VariantTy::new("(as)").expect("valid type")),
        gio::DBusCallFlags::NONE,
        5000,
        None::<&gio::Cancellable>,
    );
    reply
        .ok()
        .and_then(|reply| reply.child_value(0).get::<Vec<String>>())
        .unwrap_or_default()
        .into_iter()
        .filter(|name| is_former_name(name))
        .collect()
}

pub fn is_former_name(name: &str) -> bool {
    name == FORMER_ID
        || name
            .strip_prefix(FORMER_ID)
            .is_some_and(|rest| rest.starts_with('.'))
}

#[cfg(test)]
mod tests {
    use super::{Moved, is_former_name, move_folder};

    #[test]
    fn recognises_former_instances_and_profiles() {
        assert!(is_former_name("io.github.balthier82.Wazzup"));
        assert!(is_former_name("io.github.balthier82.Wazzup.work_2"));
        assert!(!is_former_name("io.github.balthier82.WazzupX"));
        assert!(!is_former_name("io.github.meserico.Wazzup"));
    }

    #[test]
    fn moves_a_folder_only_when_the_new_one_is_free() {
        let base = std::env::temp_dir().join(format!("wazzup-migration-{}", std::process::id()));
        let former = base.join("former");
        let current = base.join("current");
        std::fs::create_dir_all(&former).unwrap();
        std::fs::write(former.join("preferences.toml"), "x").unwrap();

        assert_eq!(move_folder(&former, &current).unwrap(), Moved::Renamed);
        assert!(current.join("preferences.toml").exists());
        assert!(!former.exists());

        std::fs::create_dir_all(&former).unwrap();
        assert_eq!(move_folder(&former, &current).unwrap(), Moved::KeptBoth);
        assert!(former.exists());
        std::fs::remove_dir_all(base).unwrap();
    }
}
