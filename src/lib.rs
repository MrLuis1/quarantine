//! `quarantine`: disposable, isolated VMs for running untrusted third-party projects.
//!
//! The binary (`src/main.rs`) is a thin CLI over this library. Every interaction with the VM
//! engine goes through [`lima`], the single gateway to `limactl`; user settings come from
//! [`config`].
#![forbid(unsafe_code)]

pub mod app;
pub mod cli;
pub mod commands;
pub mod config;
pub mod lima;
pub mod policy;
pub mod template;
pub mod ui;
