# Pause

The tray can keep the corner card off screen, including after a relaunch. Resume asks once. One action reviews the missed cards. The other moves them. A card whose due time is one day after the click does not open while outside the fixture hours.

## Sub-features

- `pause-hides` closes the corner on Pause, and the next seconds do not open it.
- `pause-tooltip` shows the tooltip `Cards are paused` and the icon is still present.
- `pause-relaunch` quits and launches again. The card is still absent and the tooltip is still paused.
- `pause-review` uses Resume, then `Review N cards from <id> now`. Cards appear one after another without the gap.
- `pause-tomorrow` uses `Show N cards from <id> tomorrow without changing how well they are remembered`. The card is absent, and a card due one day after the click does not open while outside the fixture hours.

## How to get to it (user POV)

- Open the tray menu and press Pause while a corner card is up, or while one is due.
- Press Resume. Choose review now, or show tomorrow.

## Driving it with verify-popup

Preconditions:

- The fixture root is the only root, or `RETENTION_ROOT` names it.
- Doctor reports `controls 1`. A due card may already be open.
- The tray clicks in this recipe are done by hand. `verify-popup` checks the corner surfaces only.

- **Pause.** Press Pause in the tray. The corner card closes.
- **Hidden.** Run `.cursor/skills/verify-retention-popup/bin/verify-popup wait --surface card --timeout 3 --absent`. It succeeds. A few seconds later the card is still absent.
- **Tooltip.** The tray icon is still on the bar. Its tooltip is `Cards are paused`.
- **Relaunch.** Quit from the tray and launch again. The card stays absent and the tooltip stays `Cards are paused`.
- **Review.** Press Resume, then `Review N cards from <id> now`. The cards appear one after another. The gap does not hide the next card in that set.
- **Tomorrow.** Press `Show N cards from <id> tomorrow without changing how well they are remembered`. The card is absent. A card whose due time is one day after that click does not open while outside the fixture hours.

## Gotchas

- `verify-popup` cannot click the tray menu. Those steps are by hand.
- A second process exits while the first is alive. Relaunch only after the first process has quit.
- Pause left on stays on after relaunch. Resume is the way back to ordinary timing.
