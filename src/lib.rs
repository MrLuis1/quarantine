//! `quarantine`: disposable, isolated VMs for running untrusted third-party projects.
//!
//! The binary (`src/main.rs`) is a thin CLI over this library. Every interaction with the VM
//! engine goes through [`lima`], the single gateway to `limactl`.
#![forbid(unsafe_code)]

pub mod lima;
