---
title: Rust Async & TUI Architecture
tags:
  - rust
  - architecture
  - note
status: active
---

# Rust Async & TUI Architecture

Orbit KB pairs synchronous 60fps **Ratatui** rendering on the main thread with background **Tokio** tasks for:
- **Axum** HTTP signed-token file downloads & multipart/raw browser uploads
- **Reqwest** (`rustls-tls`) external URL clipping & attachment fetching

Connected to [[Orbit Migration]] and [[Q4 Engineering Roadmap]].
