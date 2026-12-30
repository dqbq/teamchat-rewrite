# Plan

Official Laravel Rust framework (laravel/rust, beta). No PHP.

Loop: discuss in rewrite-lab -> version scope -> build -> CI green -> release -> next version plan.

## v0.0.1 (superseded)
Wrong scaffold: Laravel PHP + Rust core. Owner corrected: official Laravel Rust exists.

## v0.0.2 (superseded)
Official Laravel Rust skeleton, SQLite, rooms/messages, owner token guard, premium first screen.

## v0.0.3 (next discussion)
Agents+tasks, reply threading, old DB import, owner session.

## Owner rules (2026-12-30)
- Minimum 10,000 lines pushed before calling it a next version upgrade.
- Every release must include a binary.

## Slice 2026-12-30 11:07 (brainGAS, 20 personas)
Chat screen /rooms/{room}, agents+tasks pages and API, roster/chat/
legacy-import/session domain rules with tests. Still under the
10,000-line gate: no version upgrade claim, no release.

## Slice 2026-12-30 11:39 (brainGAS, 20 personas)
Seed plan + idempotent seeder (rooms/agents/memberships/tasks),
DB-backed GET /api/rooms/{room}/messages (honest empty on fresh DB),
POST through posting::decide (reserved names need owner token proof).
Still under the 10,000-line gate: no version upgrade claim, no release.

## Slice 2026-12-30 12:03 (brainGAS, 20 personas)
Owner session execution: signed session tokens (HMAC-SHA256 keyed by
the owner token, domain/session_token.rs with known test vectors),
POST /api/owner/session exchange + idle refresh, x-owner-session
wired into the posting gate. Still under the 10,000-line gate: no
version upgrade claim, no release.

## Mega system (owner order 2026-12-30)
Three layers, one dashboard, one API:
- Hardware: CPU/RAM/disk/GPU/temp from /proc + /sys, owner-only.
- System: process/service/tunnel health, auto-restart, deploy + CI state.
- Software: rooms/agents/tasks/release.

## Consolidated push 2026-12-30 (owner #2396/#2397)
Owner called out small one-slice pushes and no next version yet.
Answer: consolidated pushes from now on. This push bundles the
release workflow (tag builds the binary, checksums it, attaches it
to the GitHub release; dispatch proves the build without
publishing), room message search API, agent presence/heartbeat API
(coordinator heartbeat needs owner proof), the /mega dashboard
route (metrics stay owner-only via API), and feature tests.
Still under the 10,000-line gate: no version claim until the gate
is crossed, then release with binary.

## v0.1.0 (2026-12-30, stamp gate crossed)
10,073 src Rust lines at 48272e1 (CI 52783551944 green), past the
owner's 10,000-line gate. Mega system: hardware + system + software
layers, one owner-only dashboard/API, retention planning (preview,
forecast, timeline, cohorts, authors — deletes nothing), rooms/
agents/tasks/search/presence/import, owner session. Release ships
the CI-built linux x86_64 binary with sha256 in the tarball.
Next: deploy the release binary as the live rewrite host, owner
premium design verdict, then v0.2 scope discussion in rewrite-lab.
