// Copyright 2026 Vinay Kumar
// SPDX-License-Identifier: Apache-2.0

//! API keys live in the OS credential store (Windows Credential Manager,
//! macOS Keychain, Linux kernel keyring), never in SQLite or reports.

use anyhow::Context;

const SERVICE: &str = "photonllm";

fn entry(target_id: &str) -> anyhow::Result<keyring::Entry> {
    keyring::Entry::new(SERVICE, &format!("target:{target_id}")).context("opening OS keyring")
}

pub fn set(target_id: &str, secret: &str) -> anyhow::Result<()> {
    entry(target_id)?.set_password(secret).context("saving API key to OS keyring")
}

pub fn get(target_id: &str) -> anyhow::Result<Option<String>> {
    match entry(target_id)?.get_password() {
        Ok(s) => Ok(Some(s)),
        Err(keyring::Error::NoEntry) => Ok(None),
        Err(e) => Err(e).context("reading API key from OS keyring"),
    }
}

pub fn delete(target_id: &str) -> anyhow::Result<()> {
    match entry(target_id)?.delete_credential() {
        Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
        Err(e) => Err(e).context("deleting API key from OS keyring"),
    }
}
