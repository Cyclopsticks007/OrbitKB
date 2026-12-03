---
title: Cloudflare Tunnel & SSH Access
aliases:
  - Tunnel
  - SSH Access
tags:
  - project
  - infra
  - cloudflare
status: active
priority: 1
budget: 240
months: 12
---

# Cloudflare Tunnel & SSH Access

> [!IMPORTANT] Accessing Orbit KB From Restricted Workstations
> Even when desktop apps like Obsidian are blocked, standard SSH + browser HTTPS over Cloudflare Tunnel lets you read, edit, and transfer files effortlessly.

## SSH Setup

1. Run `orbit-kb /path/to/vault --public-url https://kb.example.com` inside `tmux` on your server.
2. Expose SSH via Cloudflare Zero Trust (`cloudflared access ssh`) or standard SSH.
3. Expose port `127.0.0.1:7878` on a Cloudflare Tunnel hostname (`https://kb.example.com -> http://127.0.0.1:7878`) if you want browser file downloads & drag-and-drop uploads!

## File Transfer Matrix

| Direction | Mechanism | Shortcut | Notes |
| :--- | :--- | :---: | :--- |
| Server → Laptop | Signed expiring `/dl/<token>/<file>` URL | `d` | Auto-copies URL to laptop clipboard via **OSC 52**! |
| Server → Laptop | Full Vault `.zip` bundle | `Z` | Streams compressed PKZIP archive |
| Laptop → Server | Orbit Dark Browser Portal | `P` | Drag-and-drop files over HTTPS into `Attachments/` |
| Web → Server | Built-in Async URL Fetcher | `u` / `:fetch` | Clips HTML pages to `.md` or saves PDFs/images |

See also [[Orbit Migration]] and [[Welcome to Orbit KB]].
