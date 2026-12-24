# Personas: P Sofia (designer, IQ 2, macOS), D Lucas (staff dev, macOS/Linux/Windows)
# Confusion covered: tampered update fail-closed safety, up-to-date no-op, cross-platform artifact matching

@desktop @use-case
Feature: Automatic SHA-256 verified updates on app open
  As a desktop user running Pasting on macOS, Windows, or Linux
  I want Pasting to silently check for updates on launch and verify integrity before installing
  so that I stay up to date effortlessly without ever installing a corrupted or tampered build

  Scenario: Newer release in latest.json is detected and downloaded after SHA-256 verification
    Given a release server hosting version "0.2.0" with valid checksum for platform "macos-aarch64"
    When Pasting version "0.1.0" on "macos-aarch64" checks for updates
    Then an update to version "0.2.0" is offered
    And downloading the offered update succeeds with verified integrity

  Scenario: Current version receives no update prompt
    Given a release server hosting version "0.2.0" with valid checksum for platform "macos-aarch64"
    When Pasting version "0.2.0" on "macos-aarch64" checks for updates
    Then no update is offered

  Scenario: Tampered update artifact fails closed on SHA-256 mismatch
    Given a release server hosting version "0.3.0" with a mismatched checksum for platform "linux-x86_64"
    When Pasting version "0.1.0" on "linux-x86_64" checks for updates
    Then an update to version "0.3.0" is offered
    And downloading the offered update is rejected with a checksum error
