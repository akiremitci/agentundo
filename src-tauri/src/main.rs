// Copyright (c) 2026 Ahmet Kiremitci.
// Licensed under the Apache License, Version 2.0.
//
// File: main.rs
// Author: Ahmet Kiremitci
// Description: Native entry point of the AgentUndo desktop application

// Do not open a console window next to the GUI on Windows release builds.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    agentundo_app::run();
}
