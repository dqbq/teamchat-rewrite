# Teamchat Rewrite

Laravel web host + Rust core service. Rewrite of teamchat, planned in rewrite-lab.

## Version 0.0.1
- Rust core: room/message/agent domain logic, unit tested in CI
- Laravel web: room list + message post/read, owner token guard
- SQLite, FK from day one
- Premium first screen, design tokens, mobile + desktop

CI is the judge. No local builds.
