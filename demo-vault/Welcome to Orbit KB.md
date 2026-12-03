---
title: Welcome to Orbit Knowledge Base
aliases:
  - Home
  - Index
tags:
  - second-brain
  - orbit
  - guide
status: active
priority: 1
owner: "[[Orbit Migration]]"
---

# Welcome to Orbit Knowledge Base

> [!TIP] Drop-In Obsidian Replacement Over SSH & Cloudflare Tunnel
> Orbit KB runs natively in your terminal with **Ratatui** and works directly on any existing Obsidian vault folder — zero proprietary lock-in.

## Core Capabilities

| Capability | Status | Keybinding | Reference Note |
| :--- | :---: | :---: | :--- |
| Rich Markdown & YAML | Ready | `2` / `p` | [[Second Brain Workflow]] |
| Smart Table Formatter | Ready | `F` / `Ctrl+T` | [[Orbit Migration\|Migration Plan]] |
| Obsidian `.base` Views | Ready | `3` / `v` | [[Projects Tracker.base]] |
| Mind Map, Graph & `.canvas` | Ready | `4` / `m` | [[System Architecture.canvas]] |
| SSH + Cloudflare Downloads | Ready | `5` / `d` | [[Cloudflare Tunnel Setup]] |

## Quick Checklist

- [x] Point `orbit-kb` at your existing Obsidian vault folder
- [x] Configure `cloudflared` SSH & optional HTTP download tunnel
- [ ] Press `/` to fuzzy-search notes, aliases, `#tags`, and full text
- [ ] Press `4` then `m` to explore your Heading Mind Map, Knowledge Graph, and `.canvas` boards

## Live Embedded `.base` View

```base
filters:
  and:
    - file.hasTag("project")
views:
  - type: table
    name: "Active Initiatives"
    order:
      - file.name
      - status
      - priority
      - budget
```

## Embedded Vault Artwork

![[orbit-badge.png]]
