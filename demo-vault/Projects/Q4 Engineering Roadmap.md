---
title: Q4 Engineering Roadmap
tags:
  - project
  - roadmap
status: planned
priority: 2
budget: 900
months: 3
---

# Q4 Engineering Roadmap

## Milestones

- [x] Core Second Brain Vault Indexer & Backlinks
- [x] Obsidian `.base` Query & Formula Evaluator
- [ ] Team onboarding runbooks in [[Second Brain Workflow]]
- [ ] Benchmark latency metrics from [[server-metrics.csv]]

## Service Targets

| Service | P50 Latency | P99 Latency | Owner |
| :--- | ---: | ---: | :--- |
| Vault Indexer | 2.1 ms | 8.4 ms | [[Rust Async Architecture]] |
| Base Query Engine | 0.8 ms | 3.2 ms | [[Orbit Migration]] |
| Tunnel Transfer | 11.0 ms | 29.5 ms | [[Cloudflare Tunnel Setup]] |
