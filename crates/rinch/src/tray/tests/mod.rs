mod availability;
mod bounded;
mod bus;
mod item;
mod menu;
mod no_host;
mod shutdown;
mod token;
mod update;

use super::activate::*;
use super::availability::Availability;
use super::bounded::*;
use super::item::*;
use super::menu::*;
use super::service::*;
use super::update::*;
use super::*;
use crate::menu::{Menu, MenuItem};
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

/// Every id this build registered, flattened out of the ksni entries.
pub(super) fn registered_ids(entries: &[KsniMenuEntry], out: &mut Vec<String>) {
    for entry in entries {
        match entry {
            KsniMenuEntry::Item { menu_id, .. } => out.extend(menu_id.iter().cloned()),
            KsniMenuEntry::Separator => {}
            KsniMenuEntry::Submenu { entries, .. } => registered_ids(entries, out),
        }
    }
}

/// A tray whose update thread feeds a channel instead of a ksni service.
pub(super) fn tray_with_probe() -> (TrayIcon, std::sync::mpsc::Receiver<KsniPending>) {
    let (tx, rx) = std::sync::mpsc::channel();
    let updater = KsniUpdater::spawn(move |p| {
        let _ = tx.send(p);
    })
    .unwrap();
    let tray = TrayIcon {
        service: None,
        updates: Some(Rc::new(updater)),
        _menu: RefCell::new(None),
        _activate: None,
        availability: Availability::fixed(true),
    };
    (tray, rx)
}
pub(super) fn next(rx: &std::sync::mpsc::Receiver<KsniPending>) -> KsniPending {
    rx.recv_timeout(std::time::Duration::from_secs(5))
        .expect("an update reached the service")
}
