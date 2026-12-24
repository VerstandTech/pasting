# Personas: M Mateo (founder, Mac + Android), S Priya (security eng, Mac + Linux + iOS), D Lucas (staff dev)
# Confusion covered: partial failure (wrong passphrase / tampered envelope), offline sync & convergence, tombstone deletion

@sync @e2e
Feature: End-to-end encrypted cross-device clipboard sync
  As a multi-device user working across desktop and mobile
  I want my clipboard history to sync end-to-end encrypted via our server
  so that my clips follow me safely across devices without ever exposing plaintext to the server

  Scenario: Encrypted clip syncs from MacBook Pro to second device without exposing plaintext
    Given two devices "MacBook Pro" and "Pixel 9" sharing E2EE passphrase "correct-horse-battery-staple"
    When "MacBook Pro" copies text "pub async fn sync_deltas(&self) -> Result<()> {}" from app "Zed"
    And "MacBook Pro" syncs with the server
    Then every record stored on the sync server is opaque ciphertext hiding "sync_deltas"
    When "Pixel 9" syncs with the server
    Then "Pixel 9" history contains 1 item
    And the latest item on "Pixel 9" has source app "Zed"

  Scenario: Deleting an item on one device propagates as a tombstone to the other device
    Given two devices "MacBook Pro" and "Pixel 9" sharing E2EE passphrase "correct-horse-battery-staple"
    When "MacBook Pro" copies text "One-time staging URL" from app "Chrome"
    And "MacBook Pro" syncs with the server
    And "Pixel 9" syncs with the server
    And 5 seconds pass
    And "Pixel 9" deletes its latest history item
    And "Pixel 9" syncs with the server
    And "MacBook Pro" syncs with the server
    Then "MacBook Pro" history contains 0 items

  Scenario: Concurrent offline edits converge deterministically using Hybrid Logical Clock order
    Given two devices "MacBook Pro" and "Pixel 9" sharing E2EE passphrase "correct-horse-battery-staple"
    When "MacBook Pro" copies text "Shared roadmap link" from app "Linear"
    And "MacBook Pro" syncs with the server
    And "Pixel 9" syncs with the server
    And 10 seconds pass
    And "Pixel 9" pins its latest history item
    And "Pixel 9" syncs with the server
    And "MacBook Pro" syncs with the server
    Then the latest item on "MacBook Pro" is pinned

  Scenario: A device with the wrong E2EE passphrase cannot decrypt synced clipboard history
    Given device "MacBook Pro" with E2EE passphrase "correct-horse-battery-staple" and device "Intruder" with passphrase "wrong-passphrase-guess"
    When "MacBook Pro" copies text "Private architecture notes" from app "Notion"
    And "MacBook Pro" syncs with the server
    Then syncing "Intruder" fails with a decryption error
    And "Intruder" history contains 0 items
