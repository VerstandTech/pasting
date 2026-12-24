# Personas: P Sofia (designer, IQ 2, macOS), D Lucas (staff dev, IQ 4, macOS), N Clara (ops, IQ 2, macOS)
# Confusion covered: empty/first-run state, Esc two-step clear-then-close, hover-only avoidance, keyboard + click parity

@desktop @e2e
Feature: Top-right Split Spotlight Popover navigation and preview
  As a desktop user invoking Pasting with Cmd+Shift+V or clicking the menu bar icon
  I want to browse history with arrow keys or clicks while always seeing a live preview
  so that I can confirm the exact item and paste it back into my active app immediately

  Scenario: Empty first-run state gives clear plain-language guidance
    Given the Split Spotlight Popover opens with an empty clipboard history
    Then the preview pane guides the user to press Cmd+C anywhere
    And the history rail has 0 items

  Scenario: Arrow keys navigate the history rail and keep the live preview synchronized
    Given the Split Spotlight Popover opens with recent clips:
      | content                                   | app     |
      | https://linear.app/g2i-ai/issue/GHOUSE-16 | Chrome  |
      | #6366F1                                   | Figma   |
      | cargo test --workspace                    | Ghostty |
    When the user presses Down arrow
    Then the selected history index is 1
    And the active preview item has kind "color"
    When the user presses Up arrow
    Then the selected history index is 0
    And the active preview item has kind "code"

  Scenario: Typing filters live and Escape clears search first before dismissing the popover
    Given the Split Spotlight Popover opens with recent clips:
      | content                           | app    |
      | https://dribbble.com/shots/273866 | Firefox |
      | Quarterly recruiting roadmap      | Linear |
    When the user types "dribbble" into the popover
    Then the history rail has 1 item
    When the user presses Escape
    Then the search query is empty
    And the popover remains open
    And the history rail has 2 items
    When the user presses Escape
    Then the popover is dismissed

  Scenario: Pressing Enter pastes original content while Shift+Enter pastes plain text
    Given the Split Spotlight Popover opens with recent clips:
      | content                 | app   |
      | Styled welcome message  | Slack |
    When the user presses Shift+Enter
    Then the clipboard received plain text "Styled welcome message"
    And the popover is dismissed
