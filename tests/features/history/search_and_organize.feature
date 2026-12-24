# Personas: D Lucas (staff dev, macOS desktop), N Clara (recruiting ops, macOS desktop), P Sofia (designer, macOS desktop)
# Confusion covered: formatting surprise (rich vs plain text), partial failure recovery (missing rich blob), pruning safety

@use-case
Feature: Searching, pinning, organizing, and pasting clipboard history
  As a daily copy-paster working across IDE, email, and design tools
  I want instant search, durable pins, collections, and clean plain-text paste
  so that I can find and reuse snippets without losing important items or breaking formatting

  Scenario: Instant prefix and Unicode search finds matching clips across languages
    Given a clean local Pasting store on "MacBook Pro"
    When the user copies text "Reunião de alinhamento com engenharia" from app "Slack"
    And the user copies text "pub async fn sync_deltas(&self) -> Result<()> {}" from app "Zed"
    And the user copies text "https://linear.app/g2i-ai/issue/GHOUSE-16" from app "Chrome"
    Then searching history for "sync_del" returns 1 item
    And searching history for "Reuni" returns 1 item
    And searching history for "nonexistent_token_xyz" returns 0 items

  Scenario: Pinned items stay at the top and survive automatic history pruning
    Given a clean local Pasting store on "MacBook Pro"
    When the user copies text "https://cal.com/clara/interview" from app "Chrome"
    And the user pins the latest history item
    And 5 seconds pass
    And the user copies text "Temporary scratch note 1" from app "Notes"
    And 5 seconds pass
    And the user copies text "Temporary scratch note 2" from app "Notes"
    And 5 seconds pass
    And the user copies text "Temporary scratch note 3" from app "Notes"
    And the user prunes unpinned history to keep at most 1 item
    Then the history contains 2 items
    And the latest history item preview title is "cal.com/clara/interview"

  Scenario: Items can be organized into named collections and filtered cleanly
    Given a clean local Pasting store on "MacBook Pro"
    When the user creates a collection named "Commands" with color "#6366F1"
    And the user copies text "cargo clippy --workspace --all-targets" from app "Ghostty"
    And the user assigns the latest history item to collection "Commands"
    And the user copies text "Lunch at 12:30" from app "Slack"
    Then filtering history by collection "Commands" returns 1 item

  Scenario: Pasting rich text in plain-text mode strips formatting cleanly
    Given a clean local Pasting store on "MacBook Pro"
    When the user copies rich HTML "<b style='background:#000'>Welcome aboard</b>" with plain text "Welcome aboard" from app "Slack"
    And the user pastes the latest item in "plain_text" mode
    Then the system clipboard received plain text "Welcome aboard"
    And auto-paste was triggered

  Scenario: Deleting an item removes it from history and records a sync tombstone
    Given a clean local Pasting store on "MacBook Pro"
    When the user copies text "Ephemeral snippet" from app "Notes"
    And the user deletes the latest history item
    Then the history is empty
    And the sync outbox has 2 pending changes
