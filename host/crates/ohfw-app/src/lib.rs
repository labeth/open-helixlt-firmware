// ENGMODEL-OWNER-UNIT: FU-FW-HOST-M4
//! Host application logic of the open firmware: everything that decides what the unit does,
//! with no hardware access, so it runs and is tested on a PC.
#![no_std]
extern crate alloc;

pub mod app;
pub mod bench;
pub mod controls;
pub mod drive;
pub mod editor;
pub mod engine;
pub mod files;
pub mod fixture;
pub mod follow;
pub mod format;
pub mod library;
pub mod midi;
pub mod module;
pub mod outbox;
pub mod pjson;
pub mod preset;
pub mod scenes;
pub mod tempo;
pub mod ui;
pub mod upload;
