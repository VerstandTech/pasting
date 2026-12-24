# Target public — Pasting

| Meta | Value |
|------|-------|
| **Product** | Pasting |
| **One-line positioning** | Compact, native Rust + GPUI top-right clipboard manager with always-on rich previews, source app icons, and end-to-end encrypted cross-device sync (Desktop + future Mobile). |
| **Primary geos / languages** | Global en-US first; strong secondary adoption in LatAm / Brazil (pt-BR) and Europe developer & design communities |
| **Document owner** | Verstand / Pasting Team |
| **Last updated** | 2026-12-24 |
| **Research pass date** | 2026-12-24 |
| **Confidence** | High — grounded in live 2025–2026 competitor pricing/positioning pass (Paste, Raycast, Maccy, CleanClip, PastePal, CopyClip, macOS Spotlight Clipboard) and Reddit cross-platform E2EE demand signals. |

## 1. Product job (category)

- **Category:** Native clipboard history & cross-device snippet manager (macOS-first desktop utility expanding to iOS/Android via shared Rust core + E2EE sync server).
- **Job statement:** When I copy links, code snippets, screenshots, colors, or text across multiple apps and devices, I want to instantly recall, visually preview, and paste any recent or pinned item from a non-intrusive top-right popover without leaking secrets to the cloud, so I never lose work or break my visual flow.
- **Non-jobs (out of scope):**
  - Not a general-purpose application launcher or workflow automation suite (unlike Raycast).
  - Not a full password manager or secrets vault (in fact, Pasting explicitly excludes concealed/password-manager copies).
  - Not a team wiki or long-form note editor.

## 2. Competitive landscape

| Competitor | Positioning | Who they target | How they solve the job | Price signal | Acquisition engine | Source URLs |
|------------|-------------|-----------------|------------------------|--------------|--------------------|-------------|
| **Paste** | Premium Apple-aesthetic visual clipboard shelf | Designers, writers, Apple-ecosystem power users | Full-width bottom visual card carousel, rich previews, Pinboards, private iCloud sync across Mac/iOS/iPadOS | ~$3.99/mo or ~$29.99/yr (7-day trial; lifetime & Setapp options) | App Store, Setapp, word-of-mouth among Mac creators | [pasteapp.io](https://pasteapp.io), [favtray.com](https://favtray.com) |
| **Raycast Clipboard History** | Built-in extension inside a macOS command launcher | Developers and keyboard-first Mac power users | Spotlight-style centered modal, text/code/image preview, 3-month free history, Pro adds unlimited history & OCR | Free (3 mo) / $8–$10/mo Raycast Pro | Developer community, extension marketplace | [reddit.com](https://reddit.com), [favtray.com](https://favtray.com) |
| **Maccy** | Minimalist, open-source, keyboard-first menu bar clipboard | Developers and minimalists on a single Mac | Fast local-only menu bar dropdown, instant fuzzy filter, respects password manager flags | Free open-source (MIT) / ~$9.99 App Store tip | GitHub, Homebrew, Reddit r/macapps | [snug.so](https://snug.so), [copyvee.com](https://copyvee.com) |
| **CleanClip** | Feature-rich modern macOS clipboard without subscription | Heavy copy-pasters tired of subscriptions | Menu bar + floating paste queues, smart lists, formatting presets, iCloud sync | ~$19.99–$29.99 one-time license (no permanent free tier) | Product Hunt, indie Mac blogs, Reddit | [cleanclip.cc](https://cleanclip.cc), [reddit.com](https://reddit.com) |
| **PastePal** | Pay-once Mac + iOS clipboard manager | Apple users fleeing Paste's subscription | Customizable sidebar/window UI, collections, iCloud sync to iPhone/iPad | Free basic / $14.99 one-time Pro | App Store, "Paste alternative" SEO | [favtray.com](https://favtray.com), [mausformac.com](https://mausformac.com) |
| **Apple Universal Clipboard + macOS Spotlight (`⌘Space` → `⌘4`)** | Built-in OS default | Casual Mac/iPhone users | Single-item Mac↔iOS handoff + basic short-lived Spotlight clipboard history on recent macOS | Free (OS built-in) | Pre-installed on macOS/iOS | [notchspace.com](https://notchspace.com), [snug.so](https://snug.so) |

### Category insights

- **Pains competitor landings hammer:** Losing an overwritten copy, breaking flow to dig through browser tabs/chats, re-typing recurring snippets/links, and struggling to move clips between laptop and phone.
- **Where the market is converging:** Native speed, automatic exclusion of password managers (`org.nspasteboard.ConcealedType` / `TransientType`), rich visual previews (code, color swatches, images, links), and privacy-first E2EE sync.
- **Honest wedge Pasting owns:**
  1. **Compact top-right Split Spotlight Popover (Option B)** rendered natively on GPU via Rust + GPUI — combines Paste's rich visual previews & source app icons with Maccy's compact, non-intrusive menu-bar footprint (no full-width bottom shelf covering the IDE/browser).
  2. **True cross-platform E2EE sync (`XChaCha20-Poly1305` + own Rust/Postgres/R2 backend)** — breaks Apple's iCloud lock-in so Mac + iOS + Android (and future Linux/Windows) sync with zero-knowledge privacy.
- **Risks of copying competitor claims we do not ship yet:** Must not assert live cloud sync, Cloudflare R2 blob sync, OCR image search, or iOS/Android mobile apps in Gherkin until Phases 4–5 ship them.

### Sources

- [Paste App Official](https://pasteapp.io) — accessed 2026-12-24 — pricing, Pinboards, iCloud sync, privacy exclusions.
- [Favtray macOS Clipboard Manager Comparison](https://favtray.com) — accessed 2026-12-24 — Paste, Raycast, Maccy, PastePal pricing & positioning signals.
- [CleanClip Official](https://cleanclip.cc) — accessed 2026-12-24 — one-time pricing ($19.99–$29.99) and floating paste queue positioning.
- [Reddit r/macapps & r/androidapps E2EE cross-platform clipboard threads](https://reddit.com) — accessed 2026-12-24 — Mac-to-Android gap, plaintext cloud clipboard fears, `ConcealedType` password-manager leak complaints.
- [NotchSpace / Snug macOS Clipboard Guides](https://snug.so) — accessed 2026-12-24 — macOS built-in Spotlight clipboard baseline and Maccy open-source consensus.

## 3. Market constraints

- **Subscription fatigue:** Users strongly resent paying $30/yr+ just for a clipboard utility unless cross-device E2EE sync genuinely solves multi-platform friction reliably.
- **macOS OS permission friction:** Global hotkeys work via Carbon without prompts, but synthetic `⌘V` auto-paste requires macOS Accessibility permission. Users who deny or skip Accessibility expect the item to still be copied cleanly with a clear fallback rather than silent failure.
- **High security bar:** Copying API keys, tokens, and 1Password secrets happens daily; a single accidental secret capture or unencrypted cloud upload destroys trust permanently.
- **Mixed-device reality:** Desktop (macOS) is the primary high-frequency capture surface; mobile (iOS and especially Android paired with a Mac) is the high-value recall/handoff surface.

## 4. Persona set

### Summary table

| ID | Name | Segment | IQ (1–5) | Primary? | Default JTBD lens |
|----|------|---------|----------|----------|-------------------|
| `D` | **Lucas** | Staff Full-Stack Developer (Mac + Phone) | 4 | **yes ⭐** | Fast keyboard-first recall, code/link previews, secret safety & E2EE sync |
| `P` | **Sofia** | Product Designer / Design-Ops Lead (Mac + iPhone) | 2 | **yes ⭐** | Always-on visual previews (colors, images, app icons), zero-jargon UX & recovery |
| `M` | **Mateo** | Indie Founder on Mac + Android | 3 | no | Cross-platform desktop↔mobile sync, offline resilience, reliable handoff |
| `S` | **Priya** | Security / Platform Engineer | 5 | no | Strict `ConcealedType` exclusion, zero-knowledge E2EE verification, tamper resistance |
| `N` | **Clara** | Recruiting & Ops Coordinator | 2 | no | Pinned snippets, collections, `Shift+Enter` plain-text paste without broken formatting |

---

### Personas

#### D — Lucas (Staff Full-Stack Developer) ⭐ primary

| Field | Content |
|-------|---------|
| **ID** | `D` |
| **Name** | Lucas |
| **Segment** | Keyboard-first software engineer working across IDE, browser, terminal, and Linear |
| **Primary?** | `yes` ⭐ |
| **Age range** | 26–38 |
| **Locale / language** | en-US / pt-BR bilingual, desktop-first |
| **Geography** | Brazil / Remote US tech company |
| **Occupation / hustle** | Staff Engineer building web & Rust systems |
| **Income / willingness to pay** | Comfortable paying for high-craft dev tools ($15–$30 one-time or fair sync plan), allergic to bloated Electron apps |
| **Devices** | MacBook Pro (primary 10h/day) + iPhone/Android (secondary) |
| **Core platforms** | Zed/VS Code, Chrome, Firefox, Terminal, Linear, ChatGPT/Claude, Slack, 1Password |
| **Tech / product IQ** | **4 (High)** — lives on keyboard shortcuts, reads error messages if actionable |
| **Patience budget** | < 15 seconds if `⌘⇧V` lags, steals focus badly, or loses his cursor position |
| **Job to be done (JTBD)** | When I jump between Zed, Linear, Chrome, and terminal copying code, issue links, and CLI commands, I want a tiny top-right `⌘⇧V` popover with instant keyboard navigation and readable code previews so I paste the exact item without covering my editor or leaving the keyboard. |
| **Pain points** | - Paste's bottom dock covers his IDE terminal panel every time he hits `⌘⇧V`.<br>- Maccy is fast but too cramped to tell two similar 8-line Rust functions apart before pasting.<br>- Re-copying the same command clutters history with duplicates instead of bumping the existing entry.<br>- Worries a clipboard tool will silently capture `.env` tokens or 1Password secrets.<br>- Losing a copied Linear URL or stack trace after accidentally hitting `⌘C` on a single word. |
| **Challenges** | - High context-switch rate (50+ copies/hour).<br>- Runs multiple full-screen macOS Spaces (popover MUST appear over full-screen apps).<br>- Needs consistent clipboard sync between work Mac, personal Mac, and phone without iCloud lock-in. |
| **Dreams** | - "Press `⌘⇧V`, tap `↓` twice, confirm the exact Rust function in the left preview pane, hit `↵`, and keep typing with zero mouse movement."<br>- "Every copied token from 1Password stays completely invisible to history and sync."<br>- "Native Rust speed — instant launch, negligible RAM/CPU." |
| **Triggers to seek a tool** | Paste renewal notice, frustration with bottom shelf blocking terminal, or wanting E2EE cross-device sync outside iCloud. |
| **Current workaround stack** | Paste app (`⌘⇧V`) on Mac + messaging himself on Slack/WhatsApp to send links to his phone. |
| **Competitor gravity** | Paste, Raycast Clipboard History, Maccy. |
| **Fears in-product** | Leaking credentials to a cloud DB; shortcut conflicts with existing apps; losing focus in his IDE after dismissing. |
| **Success signals** | Sees the Zed/Chrome app icon next to each row, confirms the full snippet in the left preview pane, and pastes directly at the cursor in < 1 second. |
| **Confusion risks** | - Pressing `⌘⇧V` while Paste is still running (hotkey contention).<br>- Expecting `Esc` to close immediately when a search query is active (needs predictable two-step clear-then-close or clear cue).<br>- Wondering whether a clip is synced or local-only before Phase 4 backend is linked. |
| **Gherkin implications** | Keyboard navigation (`↑`/`↓`, `Ctrl+N`/`P`, `⌘1–9`, `Tab`, `Esc`), deduplication recency bump, code/URL classification, concealed/1Password exclusion, FTS5 prefix search, E2EE round-trip. |
| **Quotes** | "Paste's previews are great, I just hate that it eats the bottom quarter of my screen."<br>"If my clipboard touches a server, it has to be encrypted before it leaves my laptop." |

##### Narrative
Lucas spends ten hours a day bouncing between Zed, Chrome, Firefox, Linear, and Ghostty/Terminal across three full-screen macOS Spaces. He copies PR URLs, Rust function signatures, `cargo test` commands, and JSON payloads constantly. He uses Paste today because recognizing the Chrome vs. Zed icon and reading a preview saves him from pasting the wrong thing, but Paste's massive bottom shelf covers his terminal every single time he triggers `⌘⇧V`. When he evaluates Pasting, his test is brutal and fast: does `⌘⇧V` open instantaneously in the top-right without blocking his editor, does typing immediately filter via FTS5, does 1Password stay invisible, and does hitting `↵` put the text straight into Zed without touching the mouse?

##### Desired vs shipped gaps

| They want | We ship today? | Gherkin stance |
|-----------|----------------|----------------|
| Top-right Split Spotlight Popover (`⌘⇧V`, arrow nav, live preview, app icons) | **yes** (Phase 2–3) | Assert full desktop behavior |
| Auto-capture (`⌘C`), dedup recency bump, FTS5 search, 1Password/concealed ignore | **yes** (Phase 1–2) | Assert full domain/use-case/desktop behavior |
| Client-side `XChaCha20-Poly1305` E2EE delta sync engine | **partial** (local crypto & sync service shipped in Phase 1; remote server in Phase 4) | Assert core E2EE sync engine now; tag live server scenarios for Phase 4 |
| Syntax color highlighting per token in code preview | **partial** (monospace code preview + language pill shipped; token-level syntax colors later) | Assert monospace code preview + language metadata, not per-token AST colors |

---

#### P — Sofia (Product Designer / Design-Ops Lead) ⭐ primary

| Field | Content |
|-------|---------|
| **ID** | `P` |
| **Name** | Sofia |
| **Segment** | Visual-first product designer juggling Figma, Dribbble, screenshots, and copy docs |
| **Primary?** | `yes` ⭐ |
| **Age range** | 25–36 |
| **Locale / language** | en-US desktop + mobile |
| **Geography** | US / Europe |
| **Occupation / hustle** | Senior Product Designer at a SaaS startup |
| **Income / willingness to pay** | Willing to pay $10–$25 one-time or $3/mo for a clean, trustworthy visual tool |
| **Devices** | MacBook Air + iPhone |
| **Core platforms** | Figma, Arc/Chrome, Dribbble, Linear, Notion, Slack |
| **Tech / product IQ** | **2 (Low)** — expects obvious visual affordances, will not read terminal logs or tinker with system flags |
| **Patience budget** | 2 minutes — if the popover looks blank or `Paste` silently does nothing, she closes the app |
| **Job to be done (JTBD)** | When I copy brand hex codes, UI screenshots, Dribbble references, and copy variations across Figma and Slack, I want to immediately see each swatch, thumbnail, and source app icon in a clean popover so I can click or arrow to the right asset with confidence. |
| **Pain points** | - Can't tell `#6366F1` from `#4F46E5` in plain-text clipboard lists without seeing the actual color swatch.<br>- Copies 6 screenshots in a row and has no idea which image is which without a visual preview.<br>- Forgets keyboard shortcuts (`⇧↵`) and looks for visible clickable buttons (`Paste`, `Plain Text`, `Pin`, `↑`, `↓`).<br>- Gets stuck when a brand-new app opens to a confusing blank window.<br>- Accidentally pastes styled Slack dark-background text into Notion/Gmail instead of plain text. |
| **Challenges** | - Low tolerance for developer jargon (never wants to see "HLC", "FTS5", "outbox", or "Accessibility CGEvent error").<br>- Needs clickable buttons as first-class citizens alongside keyboard arrows.<br>- Often works on a 13" MacBook Air where screen real estate is tight. |
| **Dreams** | - "Open Pasting on the top-right, immediately see the purple color swatch and Figma icon, click Paste, done."<br>- "Even on day one, the empty state tells me clearly what to do."<br>- "Pin my 5 core brand hex colors and portfolio link so they never scroll away." |
| **Triggers to seek a tool** | Overwriting a Figma hex code or screenshot she hadn't saved yet; wanting a lighter, cleaner replacement for Paste. |
| **Current workaround stack** | Paste trial or sticking hex codes into a messy Apple Notes scratchpad. |
| **Competitor gravity** | Paste, PastePal, CleanClip. |
| **Fears in-product** | Clicking the wrong button and permanently losing a pinned asset; being forced into scary macOS system permission dialogs without explanation. |
| **Success signals** | Sees the live color swatch / image thumbnail / source app icon right away, clicks `↑`/`↓` or `Paste` / `Plain Text` / `Pin`, and immediately sees the feedback. |
| **Confusion risks** | - **Empty / first run:** Opening Pasting before copying anything and thinking it's broken.<br>- **Hover-only meaning:** Relying on invisible shortcuts without visible action buttons.<br>- **Partial failure / Recovery:** If macOS Accessibility permission blocks auto-paste, expecting clear fallback instead of silent failure.<br>- **Tab filter surprise:** Clicking `Images` tab and seeing an empty list when she has text clips in `History`. |
| **Gherkin implications** | Forces clear empty-state guidance, clickable `↑`/`↓`/`Paste`/`Plain Text`/`Pin`/`Delete` buttons (no shortcut-only traps), color swatch & image preview visibility, tab empty-state recovery, and non-jargon UI copy. |
| **Quotes** | "If I can't see the actual color square or screenshot preview, a clipboard manager is useless to me."<br>"Just give me a clear Paste and Plain Text button — I never remember Shift-Enter." |

##### Narrative
Sofia designs SaaS dashboards on a 13-inch MacBook Air. Half her day is copying `#6366F1` tokens from Figma, grabbing UI screenshots to drop into Linear tickets, and moving copy from Slack into Notion. She tried Maccy once and uninstalled it within five minutes because she couldn't see her color swatches or screenshots clearly, and she tried Paste but hated how the bottom bar swallowed her Figma bottom toolbar. With Pasting's compact top-right Split Spotlight Popover, she clicks the menu bar clipboard icon (or presses `⌘⇧V`), sees the Figma icon and a live swatch or image preview on the left, and uses the visible `Paste`, `Plain Text`, `Pin`, and `↑`/`↓` buttons without ever touching a config file.

##### Desired vs shipped gaps

| They want | We ship today? | Gherkin stance |
|-----------|----------------|----------------|
| Live color swatch, image preview, source app icon, clickable `Paste`/`Plain Text`/`Pin`/`↑`/`↓` buttons | **yes** (Phase 2–3) | Assert full desktop behavior |
| Clear empty state on first launch and empty filter tabs | **yes** (Phase 3) | Assert clear empty-state guidance |
| Rich OG thumbnail images fetched automatically for copied links | **no** (planned enrichment enhancement) | Out of scope for Phase 3.5; assert domain badge + URL preview honestly |
| iPhone companion app synced to Mac | **no** (Phase 5) | Out of scope for Phase 3.5; gated to Phase 5 `@mobile` scenarios |

---

#### M — Mateo (Indie Founder on Mac + Android)

| Field | Content |
|-------|---------|
| **ID** | `M` |
| **Name** | Mateo |
| **Segment** | Cross-ecosystem MacBook + Android founder moving links/snippets between desk and phone |
| **Primary?** | `no` |
| **Age range** | 28–42 |
| **Locale / language** | es / en-US, desktop + mobile |
| **Geography** | Latin America / Remote |
| **Occupation / hustle** | SaaS founder handling product, sales, and customer support |
| **Income / willingness to pay** | Pragmatic ($15–$25 one-time or ~$3/mo if Mac↔Android sync just works) |
| **Devices** | MacBook Pro + Google Pixel (Android) |
| **Core platforms** | Chrome, WhatsApp Web/Mobile, Linear, Stripe Dashboard, Gmail |
| **Tech / product IQ** | **3 (Medium)** — compares 2–3 tools, willing to set up a sync passphrase once |
| **Patience budget** | 5 minutes for initial pairing; zero patience for dropped sync or duplicate chaos |
| **Job to be done (JTBD)** | When I copy a customer link, payment reference, or screenshot on my Mac and step away with my Android phone (or vice versa), I want it waiting in my encrypted clipboard history across both devices even if one device was briefly offline. |
| **Pain points** | - Apple Universal Clipboard, Paste, PastePal, and CleanClip all lock him out because he uses Android.<br>- Messaging himself links on WhatsApp clutters his chats and leaks history.<br>- Offline copies on a train/flight either get lost or create conflicting duplicates when reconnecting. |
| **Challenges** | - Mixed OS environment (macOS + Android).<br>- Unstable mobile networks requiring offline outbox queueing and clean conflict merging. |
| **Dreams** | - "Copy on Mac, open Pasting on Android 1 second later, tap to copy and reply."<br>- "Delete a sensitive snippet on one device and know it disappears from all devices." |
| **Triggers to seek a tool** | Tired of emailing/WhatsApping links to himself across Mac and Android. |
| **Current workaround stack** | Self-DM on WhatsApp + KDE Connect (which drops on different Wi-Fi networks). |
| **Competitor gravity** | KDE Connect, ClipRelay, PastePal (blocked by iOS-only). |
| **Fears in-product** | Losing clips captured while offline; sync overwriting newer edits from another device. |
| **Success signals** | Sees "Synced" status, offline edits merge cleanly without losing pins or reviving deleted items. |
| **Confusion risks** | - Expecting deleted items to stay deleted on reconnect (tombstone propagation).<br>- Entering the wrong E2EE passphrase on his second device and seeing an unhelpful error instead of a clear recovery prompt. |
| **Gherkin implications** | Offline outbox queueing, multi-device LWW HLC merge, tombstone delete propagation, wrong-key/passphrase failure handling, future `@mobile` E2EE sync flows. |
| **Quotes** | "Every great Mac clipboard app assumes I have an iPhone. I just want Mac + Android sync that doesn't spy on me." |

##### Narrative
Mateo runs a small SaaS from a MacBook Pro while living on a Pixel phone when away from his desk. Every popular Mac clipboard app locks sync inside iCloud, forcing him back into a messy "Saved Messages" WhatsApp thread to move URLs, support IDs, and screenshots between devices. He cares deeply about offline reliability—if he pins a link on a flight and deletes an old snippet on his phone, both devices must converge deterministically without losing work or resurrecting deleted clips.

##### Desired vs shipped gaps

| They want | We ship today? | Gherkin stance |
|-----------|----------------|----------------|
| Local-first offline outbox + HLC merge + tombstone deletes | **yes** (Phase 1 core + SQLite) | Assert in `@sync` / `@use-case` scenarios |
| Live Axum + Postgres + Cloudflare R2 sync server | **no** (Phase 4) | Plan for Phase 4 `@sync` integration/E2E |
| Native Android mobile client via UniFFI | **no** (Phase 5) | Plan for Phase 5 `@mobile` Maestro E2E |

---

#### S — Priya (Security & Platform Engineer)

| Field | Content |
|-------|---------|
| **ID** | `S` |
| **Name** | Priya |
| **Segment** | Security-first infrastructure engineer handling production secrets daily |
| **Primary?** | `no` |
| **Age range** | 30–44 |
| **Locale / language** | en-US, desktop-first |
| **Geography** | US / Canada / EU |
| **Occupation / hustle** | Principal Infrastructure / Security Engineer |
| **Income / willingness to pay** | Will pay for auditable open-core / zero-knowledge tooling; will not use opaque cloud apps |
| **Devices** | MacBook Pro + Linux workstation + iPhone |
| **Core platforms** | 1Password, Bitwarden, Terminal, Zed, AWS Console, GitHub |
| **Tech / product IQ** | **5 (Expert)** — inspects encryption schemes, AAD bindings, and pasteboard exclusion lists |
| **Patience budget** | Zero patience for any security sloppiness |
| **Job to be done (JTBD)** | When I copy infrastructure commands and runbook links all day alongside 1Password/Bitwarden credentials, I want guarantees that concealed/password-manager copies are never persisted and any synced data is authenticated-encrypted on-device before leaving my machine. |
| **Pain points** | - Legacy clipboard managers silently logged her 1Password master tokens in plaintext SQLite.<br>- Cloud clipboard apps don't bind ciphertext AAD to user/entity IDs, risking replay or swap attacks.<br>- Wants predictable size caps so copying a 500MB binary blob doesn't freeze her machine. |
| **Challenges** | - Strict corporate security compliance.<br>- Zero tolerance for plaintext leakage on relay servers or R2 buckets. |
| **Dreams** | - "1Password and Bitwarden copies never hit disk, period."<br>- "Even if the sync server and R2 bucket are dumped, attackers only see `XChaCha20-Poly1305` ciphertext." |
| **Triggers to seek a tool** | Security review banning non-E2EE clipboard managers. |
| **Current workaround stack** | Local-only Maccy with strict ignore list; no cross-device sync. |
| **Competitor gravity** | Maccy, ClipRelay (local BLE only). |
| **Fears in-product** | Silent capture of concealed pasteboard types; corrupted/tampered sync envelopes being accepted silently. |
| **Success signals** | Copies from 1Password/Bitwarden or with `ConcealedType` never appear in history or outbox; tampered AAD or wrong key fails loudly with a crypto error. |
| **Confusion risks** | - Assuming an ignored copy failed due to a bug vs. intentional privacy protection. |
| **Gherkin implications** | Strict privacy policy scenarios (`ConcealedType`, `TransientType`, `AutoGeneratedType`, ignored bundle IDs), max text/image byte cap enforcement, `XChaCha20-Poly1305` AAD tamper rejection, server-blind ciphertext assertions. |
| **Quotes** | "If a clipboard manager captures a single 1Password copy, it's uninstalled in ten seconds." |

##### Narrative
Priya rotates production keys, debugs Kubernetes clusters, and writes Terraform all day on a MacBook Pro. She wants clipboard history for long `kubectl` commands and runbook links, but refuses to run any tool that logs password manager copies or transmits plaintext to a server. Her trust depends on verifiable invariants: concealed pasteboard markers and password-manager bundle IDs are dropped before touching SQLite, oversized blobs are rejected safely, and every sync delta is `XChaCha20-Poly1305` encrypted with `(user_id, entity_id, schema_version)` AAD binding.

##### Desired vs shipped gaps

| They want | We ship today? | Gherkin stance |
|-----------|----------------|----------------|
| `PrivacyPolicy` blocking `ConcealedType`, `TransientType`, `AutoGeneratedType`, 1Password/Bitwarden/Keychain + size limits | **yes** (Phase 1–2) | Assert strictly in `@domain` & `@use-case` |
| Client-side `XChaCha20-Poly1305` + Argon2id/HKDF + AAD tamper rejection | **yes** (Phase 1) | Assert strictly in `@sync` & crypto tests |
| User-editable custom ignored apps UI & self-destruct timers | **no** (planned settings UI) | Out of scope for Phase 3.5 |

---

#### N — Clara (Recruiting & Operations Coordinator)

| Field | Content |
|-------|---------|
| **ID** | `N` |
| **Name** | Clara |
| **Segment** | High-volume text & link communicator reusing recurring templates across email, Slack, and ATS |
| **Primary?** | `no` |
| **Age range** | 24–35 |
| **Locale / language** | pt-BR / en-US, desktop-first |
| **Geography** | Brazil / Global remote |
| **Occupation / hustle** | Technical Recruiter / Ops Coordinator |
| **Income / willingness to pay** | Budget-sensitive; prefers free local tier or company-expensed tool (~$2–$3/mo) |
| **Devices** | MacBook Air |
| **Core platforms** | Gmail, LinkedIn, Linear, Slack, Google Docs, Calendly |
| **Tech / product IQ** | **2 (Low)** — uses core flows daily, avoids complex settings |
| **Patience budget** | 2–3 minutes |
| **Job to be done (JTBD)** | When I send interview instructions, scheduling links, and job descriptions across Gmail and Slack all day, I want my favorite snippets pinned at the top and one-click Plain Text paste so I never paste ugly dark-mode backgrounds into candidate emails. |
| **Pain points** | - Pasting from dark-mode Slack/Linear into Gmail carries ugly background boxes unless stripped to plain text.<br>- Frequently used links get pushed off the bottom of history by daily churn unless pinned.<br>- Pruning old history must never delete her pinned templates. |
| **Challenges** | - Heavy formatting mismatch across web apps.<br>- Needs fast search across both English and Portuguese accents/words. |
| **Dreams** | - "Pin my 5 recurring links once and never lose them when history cleans itself up."<br>- "Click `Plain Text` and paste clean text straight into Gmail." |
| **Triggers to seek a tool** | Embarrassment after sending a candidate email with mismatched dark-gray copied styling. |
| **Current workaround stack** | Google Doc full of copy-paste templates + Paste Pinboards. |
| **Competitor gravity** | Paste, CopyClip. |
| **Fears in-product** | Automatic history cleanup deleting her pinned templates; losing track of which collection a link is in. |
| **Success signals** | Pinned items always stay at the top (`Pinned` tab & main list), survive history pruning, and `Plain Text` strips HTML/RTF formatting cleanly. |
| **Confusion risks** | - **Wrong mental model:** Expecting `Delete` to keep a backup vs. removing from history.<br>- **Formatting surprise:** Pasting rich text expecting plain text unless `Plain Text` / `⇧↵` is obvious. |
| **Gherkin implications** | Pinned-first ordering, `prune_unpinned_older_than` preserving pinned items, `PlainTextOnly` paste stripping HTML/RTF, Unicode/accented FTS5 search, collection assignment. |
| **Quotes** | "I just want my pinned links to stay put forever and paste without bringing Slack's weird fonts into Gmail." |

##### Narrative
Clara coordinates dozens of interviews a week across Gmail, Slack, LinkedIn, and Linear. She relies on a small set of pinned Calendly links, interview rubrics, and greeting templates alongside fast search over recent candidate names and URLs. Her biggest daily annoyance is pasting styled dark-mode text into bright-white candidate emails—making Pasting's explicit `Plain Text` (`⇧↵`) action and durable `Pinned` items that survive history pruning indispensable to her workflow.

##### Desired vs shipped gaps

| They want | We ship today? | Gherkin stance |
|-----------|----------------|----------------|
| Pinning, pinned-first sorting, prune protection, `Plain Text` (`⇧↵`) paste, Unicode FTS5 search | **yes** (Phase 1–3) | Assert in `@use-case` & `@desktop` |
| Collection creation/assignment in core + SQLite | **yes** (Phase 1) | Assert in `@use-case` / integration tests |
| Custom collection tab management UI in desktop popover | **no** (Phase 3 uses fixed filter tabs; custom collection UI planned) | Do not assert custom collection UI in `@desktop` yet |

---

## 5. Fluency defaults for Gherkin

| When writing… | Design for persona IQ | Notes |
|---------------|----------------------|-------|
| Empty / first-run / onboarding | **IQ 2 (`P — Sofia`)** | Clear plain-language guidance ("Press ⌘C anywhere — items appear here automatically"); zero jargon |
| Visual preview & clickable actions | **IQ 2 (`P — Sofia`)** | Every core action (`Paste`, `Plain Text`, `Pin`, `Delete`, `↑`, `↓`) must work via mouse click AND keyboard |
| Keyboard power flows (`⌘⇧V`, `⌘1–9`, `Ctrl+N/P`, FTS5) | **IQ 4 (`D — Lucas`)** | Fast keyboard paths must never break IQ 2 visual clarity |
| Privacy & E2EE invariants | **IQ 5 (`S — Priya`)** | Concealed pasteboard exclusion, AAD verification, zero server plaintext |
| Cross-device offline/conflict sync | **IQ 3 (`M — Mateo`)** | Deterministic HLC convergence, tombstone deletes, clear error on wrong passphrase |

**Rule:** IQ is product literacy + patience budget—not a judgment of intelligence.

## 6. Confusion classes to prefer

- **Empty / first run:** Opening the popover with zero captured items or switching to an empty filter tab (`Images`, `Pinned`).
- **Wrong mental model:** Expecting `Esc` to close immediately when a search filter is active; expecting ignored password-manager copies to show up.
- **Hover-only meaning:** Hiding paste/pin/arrow controls behind invisible shortcuts instead of visible buttons.
- **Idempotent re-entry:** Copying the exact same text/link twice must deduplicate and bump recency rather than creating duplicate rows.
- **Partial failure / Recovery:** Missing image/rich-text blob on paste (graceful plain-text fallback for rich text, explicit error for missing image); Accessibility permission unavailable for synthetic `⌘V`; wrong E2EE passphrase or tampered AAD rejected safely.
- **Mobile thumb (Phase 5):** Full scrollable history rail and primary copy/pin targets reachable on iOS/Android screens.

## 7. Product-truth guardrails

- **Shipped today (Phases 0–3):** Local-first Rust core (`pasting-domain`, `pasting-application`, `pasting-protocol`, `pasting-infra-local` with SQLite + FTS5 + `FsBlobStore` + `XChaCha20-Poly1305` E2EE), macOS native adapter (`NSPasteboard`, `NSWorkspace` icon/accent extraction, `⌘⇧V` Carbon hotkey, `NSStatusItem` tray, `CGEvent` `⌘V`), and GPUI Split Spotlight Popover (`apps/desktop`).
- **Not shipped yet (do NOT assert in Phase 3.5 Gherkin as live features):**
  - Remote Axum + PostgreSQL + Cloudflare R2 sync server (Phase 4)
  - Live WebSocket push notifications between remote devices (Phase 4)
  - Async link OG-image scraping (planned enhancement)
  - Native iOS / Android mobile apps & UniFFI bindings (Phase 5)
  - Custom user-editable collection tabs / ignored-app settings UI in desktop popover (planned enhancement)

## 8. Open questions

| ID | Question | Owner | Status |
|----|----------|-------|--------|
| Q1 | Should desktop popover eventually show custom user-created collections alongside built-in filter tabs (`History`, `Pinned`, `Links`, `Code`, `Images`)? | Product / Design | open |
| Q2 | For Phase 4 pricing/hosting, will users self-host `apps/server` or connect to a Verstand-hosted sync instance (or both)? | Product | open |

## 9. Changelog

| Date | Change |
|------|--------|
| 2026-12-24 | Initial competitive research pass (Paste, Raycast, Maccy, CleanClip, PastePal, Apple Universal Clipboard, Reddit E2EE threads) and 5 personas (`D — Lucas`, `P — Sofia`, `M — Mateo`, `S — Priya`, `N — Clara`). |
