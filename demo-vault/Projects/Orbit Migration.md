---
title: Orbit Second Brain Migration
aliases:
  - Migration
tags:
  - project
  - rust
  - second-brain
status: in-progress
priority: 1
budget: 1200
months: 3
---

# Orbit Second Brain Migration

Migrating our entire corporate engineering knowledge base from desktop Obsidian to **Orbit KB** hosted on our home/cloud Linux server and accessed securely via [[Cloudflare Tunnel Setup]].

## Architecture Pillars

### Storage & Zero Lock-In
- Plain `.md` files with standard YAML frontmatter
- Native Obsidian `.base` YAML databases & `.canvas` spatial JSON boards
- Safe trash directory under `.orbit-kb/trash/`

### Smart Table Engine
- Automatically detects standard, missing-pipe, and tab-separated tables
- Preserves `[[Wikilink|Aliases]]` inside table cells without breaking columns!

### Linked Notes
- Back to [[Welcome to Orbit KB|Home]]
- Related engineering notes: [[Rust Async Architecture]]
