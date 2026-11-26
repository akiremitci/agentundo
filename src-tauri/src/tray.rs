// Copyright (c) 2026 Ahmet Kiremitci.
// Licensed under the Apache License, Version 2.0.
//
// File: tray.rs
// Author: Ahmet Kiremitci
// Description: System tray / menu bar icon, menu and status rendering

//! Native tray icon and menu.
//!
//! The tray is the only part of the application that is visible while the
//! window is hidden, so it must state the monitoring state truthfully instead
//! of hiding a pause or an error. It offers the same actions as the Settings
//! screen and never performs work of its own: every handler delegates to
//! `desktop`, which owns persistence and the monitor.

use tauri::menu::{Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Manager, Wry};

use crate::desktop;
use crate::monitor::{Monitor, MonitorStatus};

/// Menu identifiers, kept in one place so a handler cannot drift from the item.
const ID_OPEN: &str = "tray-open";
const ID_STATUS: &str = "tray-status";
const ID_PAUSE: &str = "tray-pause";
const ID_RESUME: &str = "tray-resume";
const ID_SETTINGS: &str = "tray-settings";
const ID_QUIT: &str = "tray-quit";

/// Handles of the menu items whose text or enabled state changes at runtime.
pub struct TrayState {
    icon: TrayIcon<Wry>,
    open: MenuItem<Wry>,
    status: MenuItem<Wry>,
    pause: MenuItem<Wry>,
    resume: MenuItem<Wry>,
    settings: MenuItem<Wry>,
    quit: MenuItem<Wry>,
}

/// Localised strings of the tray menu.
struct TrayStrings {
    open: &'static str,
    status_active: &'static str,
    status_paused: &'static str,
    status_error: &'static str,
    pause: &'static str,
    resume: &'static str,
    settings: &'static str,
    quit: &'static str,
}

fn strings(locale: &str) -> TrayStrings {
    if locale == "tr" {
        TrayStrings {
            open: "AgentUndo'yu Aç",
            status_active: "Durum: Etkin",
            status_paused: "Durum: Duraklatıldı",
            status_error: "Durum: Hata",
            pause: "İzlemeyi Duraklat",
            resume: "İzlemeye Devam Et",
            settings: "Ayarlar",
            quit: "AgentUndo'dan Çık",
        }
    } else {
        TrayStrings {
            open: "Open AgentUndo",
            status_active: "Status: Active",
            status_paused: "Status: Paused",
            status_error: "Status: Error",
            pause: "Pause Monitoring",
            resume: "Resume Monitoring",
            settings: "Settings",
            quit: "Quit AgentUndo",
        }
    }
}

/// Builds the tray icon and menu and registers the event handlers.
pub fn setup(app: &AppHandle) -> tauri::Result<()> {
    let strings = strings(&desktop::stored_locale(app));
    let open = MenuItem::with_id(app, ID_OPEN, strings.open, true, None::<&str>)?;
    let status = MenuItem::with_id(app, ID_STATUS, strings.status_active, false, None::<&str>)?;
    let pause = MenuItem::with_id(app, ID_PAUSE, strings.pause, true, None::<&str>)?;
    let resume = MenuItem::with_id(app, ID_RESUME, strings.resume, false, None::<&str>)?;
    let settings = MenuItem::with_id(app, ID_SETTINGS, strings.settings, true, None::<&str>)?;
    let quit = MenuItem::with_id(app, ID_QUIT, strings.quit, true, None::<&str>)?;

    let menu = Menu::with_items(
        app,
        &[
            &open,
            &status,
            &PredefinedMenuItem::separator(app)?,
            &pause,
            &resume,
            &PredefinedMenuItem::separator(app)?,
            &settings,
            &quit,
        ],
    )?;

    let icon = tauri::image::Image::from_bytes(include_bytes!("../icons/32x32.png"))?;

    let tray = TrayIconBuilder::with_id("main-tray")
        .icon(icon)
        // A macOS menu bar icon must follow the system appearance, so the icon
        // is drawn as a template mask there. Other platforms keep the colour
        // icon because their tray does not interpret templates.
        .icon_as_template(cfg!(target_os = "macos"))
        .tooltip("AgentUndo")
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(|app, event| match event.id.as_ref() {
            ID_OPEN => desktop::show_main_window(app),
            ID_PAUSE => desktop::apply_pause(app, true),
            ID_RESUME => desktop::apply_pause(app, false),
            ID_SETTINGS => desktop::open_settings(app),
            ID_QUIT => desktop::request_quit(app),
            _ => {}
        })
        .on_tray_icon_event(|tray, event| {
            // A left click on the icon opens the window; the menu stays on the
            // right click (or on left click where the platform expects it).
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
            {
                desktop::show_main_window(tray.app_handle());
            }
        })
        .build(app)?;

    app.manage(TrayState {
        icon: tray,
        open,
        status,
        pause,
        resume,
        settings,
        quit,
    });

    refresh(app);
    Ok(())
}

/// Re-reads the monitor state and the stored locale and updates the menu.
pub fn refresh(app: &AppHandle) {
    let Some(tray) = app.try_state::<TrayState>() else {
        return;
    };
    let status = app.state::<Monitor>().status();
    let strings = strings(&desktop::stored_locale(app));
    apply_labels(&tray, &status, &strings);
    apply_enabled(&tray, &status);

    let _ = tray.open.set_text(strings.open);
    let _ = tray.settings.set_text(strings.settings);
    let _ = tray.quit.set_text(strings.quit);
}

/// Status line text for the current state.
///
/// An error is never hidden behind "Active": the menu bar is the only thing the
/// user can see while the window is closed, so a failed watcher must be visible
/// there.
fn status_text(status: &MonitorStatus, strings: &TrayStrings) -> &'static str {
    if status.last_error.is_some() {
        strings.status_error
    } else if status.state == "paused" {
        strings.status_paused
    } else {
        strings.status_active
    }
}

fn apply_labels(tray: &TrayState, status: &MonitorStatus, strings: &TrayStrings) {
    let _ = tray.status.set_text(status_text(status, strings));
    let _ = tray.pause.set_text(strings.pause);
    let _ = tray.resume.set_text(strings.resume);

    // The tooltip carries the detail the menu line has no room for.
    let tooltip = match &status.last_error {
        Some(error) if status.state == "paused" => {
            format!("AgentUndo — {}: {error}", strings.status_paused)
        }
        Some(error) => format!("AgentUndo — {error}"),
        None if status.state == "paused" => format!("AgentUndo — {}", strings.status_paused),
        None => "AgentUndo".to_string(),
    };
    let _ = tray.icon.set_tooltip(Some(tooltip));
}

fn apply_enabled(tray: &TrayState, status: &MonitorStatus) {
    let paused = status.state == "paused";
    let _ = tray.pause.set_enabled(!paused);
    let _ = tray.resume.set_enabled(paused);
}
