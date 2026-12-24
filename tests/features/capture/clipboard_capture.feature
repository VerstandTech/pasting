# Personas: D Lucas (staff dev, macOS desktop), P Sofia (designer, macOS desktop), S Priya (security eng, macOS desktop)
# Confusion covered: idempotent re-entry, wrong mental model (privacy ignore), empty/whitespace input, oversized payload

@use-case @domain
Feature: Automatic clipboard capture and privacy filtering
  As a desktop user copying links, code, colors, screenshots, and credentials across apps
  I want Pasting to automatically classify and deduplicate my copies while ignoring secrets
  so that my history stays rich, clean, and safe to sync

  Scenario Outline: Copied text is automatically classified for rich previewing
    Given a clean local Pasting store on "MacBook Pro"
    When the user copies text "<content>" from app "<app>"
    Then the latest history item has kind "<kind>"
    And the latest history item shows source app "<app>"

    Examples:
      | content                                          | app     | kind       |
      | https://linear.app/g2i-ai/issue/GHOUSE-16        | Chrome  | link       |
      | #6366F1                                          | Figma   | color      |
      | pub async fn sync_deltas(&self) -> Result<()> {} | Zed     | code       |
      | cargo test --workspace --all-targets             | Ghostty | code       |
      | {"service":"pasting","e2ee":true}                | Zed     | code       |
      | Follow up with design team on Thursday           | Slack   | plain_text |

  Scenario: Copying the exact same content twice deduplicates and bumps recency
    Given a clean local Pasting store on "MacBook Pro"
    When the user copies text "https://dribbble.com/shots/27386635" from app "Firefox"
    And 10 seconds pass
    And the user copies text "Second item in history" from app "Slack"
    And 10 seconds pass
    And the user copies text "https://dribbble.com/shots/27386635" from app "Firefox"
    Then the history contains 2 items
    And the latest history item preview title is "dribbble.com/shots/27386635"

  Scenario: Concealed pasteboard items from password managers are never captured
    Given a clean local Pasting store on "MacBook Pro"
    When a concealed secret "hunter2-prod-token" is copied with marker "org.nspasteboard.ConcealedType"
    And text "super-secret-vault-key" is copied from bundle "com.1password.1password" named "1Password"
    Then the history is empty
    And the sync outbox has 0 pending changes

  Scenario: Whitespace-only copies are ignored cleanly
    Given a clean local Pasting store on "MacBook Pro"
    When the user copies text "    \n\t   " from app "Zed"
    Then the history is empty

  Scenario: Copied PNG screenshots are stored as image blobs with dimensions
    Given a clean local Pasting store on "MacBook Pro"
    When the user copies a 320 by 180 PNG image from app "Figma"
    Then the latest history item has kind "image"
    And the latest history item preview title contains "320×180"
