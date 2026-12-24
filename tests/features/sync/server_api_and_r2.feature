# Personas: M Mateo (founder, Mac + Android), S Priya (security eng), D Lucas (staff dev)
# Confusion covered: unauthenticated access rejection, tenant isolation, R2 presigned blob scoping, real-time wakeup

@sync @e2e
Feature: Sync backend HTTP API, device auth, and Cloudflare R2 blob tickets
  As a multi-device Pasting user syncing encrypted clips across desktop and mobile
  I want a secure separate sync backend with device auth, tenant isolation, and Cloudflare R2 blob tickets
  so that my devices sync rapidly without exposing my clipboard or leaking data across accounts

  Scenario: Unauthenticated sync requests are rejected cleanly
    Given a running Pasting sync server
    When an unauthenticated client attempts to pull sync deltas
    Then the server responds with status 401

  Scenario: Two registered devices sync E2EE clips over live HTTP without exposing plaintext
    Given a running Pasting sync server
    And user "mateo@verstand.dev" registers device "MacBook Pro" and device "Pixel 9" sharing E2EE passphrase "mateo-sync-passphrase"
    When "MacBook Pro" copies text "https://linear.app/verstand/issue/PST-42" from app "Chrome"
    And "MacBook Pro" syncs over HTTP with the live server
    And "Pixel 9" syncs over HTTP with the live server
    Then "Pixel 9" history contains 1 item
    And the latest item on "Pixel 9" has source app "Chrome"

  Scenario: Different users are strictly isolated on the sync server
    Given a running Pasting sync server
    And user "alice@verstand.dev" registers device "Alice Mac" sharing E2EE passphrase "alice-secret-pass"
    And user "bob@verstand.dev" registers device "Bob Mac" sharing E2EE passphrase "bob-secret-pass"
    When "Alice Mac" copies text "Alice private token" from app "Zed"
    And "Alice Mac" syncs over HTTP with the live server
    And "Bob Mac" syncs over HTTP with the live server
    Then "Bob Mac" history contains 0 items

  Scenario: Authenticated device receives a scoped Cloudflare R2 presigned upload ticket
    Given a running Pasting sync server
    And user "sofia@verstand.dev" registers device "Sofia MacBook Air" sharing E2EE passphrase "sofia-secret-pass"
    When "Sofia MacBook Air" requests a Cloudflare R2 upload ticket for a 4096 byte encrypted blob
    Then the server returns a valid SigV4 presigned R2 URL scoped to that user
