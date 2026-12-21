# Rust review follow-up

The 20 December 2026 review compared Rust `f879c3d` with Happy Bot KDE
`b5f724f`. The IDs below follow that review. The [capability table](CAPABILITIES.md)
lists live checks and remaining limits. All failure injection, account fixtures,
deletion, migration and rollback tests use disposable data.

## High priority

The [reproduction suite](../tests/review/regression.py) covers H01 through H14
and M21. Each row describes the outcome and an additional check where applicable.

| ID | Change | Regression coverage |
|---|---|---|
| H01 | Verify Rust ownership under the install lock before invoking a client or removing units | Absent Rust install, mixed unit owners and command collisions |
| H02 | Bind undo to the original item and a recursive digest of the result. Recheck before reversal | Replacement at the same path, in-place edits, directories and generated files |
| H03 | Preserve current facts during ordinary settings writes and refresh the parent after an explicit memory edit | Stale forms after adding, editing and deleting facts |
| H04 | Reject stale revisions. Queue edits on each page and reapply disjoint changes after a fresh read | Rapid controls, two windows and a conflicting writer |
| H05 | Serialize location changes through initialization and the final metadata save | Four simultaneous choices and a restart |
| H06 | Roll back unsuccessful initialization, including partial links and pending locations | Rejected history destination released before restart |
| H07 | Build full backups from persisted chats, preserving the saved revision | Disabled retention, pin after re-enabling history, saved and unsaved revisions, failed save |
| H08 | Filter chats before staging and reconcile accepted imports after releasing the archive lock | Routine units, photo sources, pinned and expired chats, failed retention cleanup and retry |
| H09 | Wait for committed tool writes on cancellation and retain the result. Report uncertainty when necessary | Cancellation before commitment and during a delayed service change |
| H10 | Resolve Reply-To, recipients and subject before asking and bind approval to the prepared message | Simulated mailbox, explicit override, refusal and changed source |
| H11 | Retry failed reminders independently | Unreadable task list and a notification failure isolated to one item |
| H12 | Keep unavailable usage separate from measured zero. Pause capped paid requests with incomplete charges | Missing and partial counts, compatibility retry, interrupted stream, rejection and failed ledger write |
| H13 | Reserve capped online picture charges, including test pictures. Keep unreported spending unknown unless a price is configured | Over-limit, broken and unrelated records, concurrent samples, partial counts, rejected requests, write failure, restart and UI state |
| H14 | Resolve settings after attachment extraction and release the chat claim on every exit | Remove the model during PDF extraction and continue the same conversation |

## Other behavior

| ID | Change | Regression coverage |
|---|---|---|
| M01 | Default locations only on a missing record and preserve damaged metadata | Read failures, malformed records and first run |
| M02 | Validate the destination and apply private root permissions before switching | Read history through the moved root and verify descendant modes |
| M03 | Resume every paused helper on an unsuccessful move and include restart errors | Second stop fails with both successful and failed recovery |
| M04 | Replace only matching library paths in argument lists | Repeated flags and positional arguments |
| M05 | Refresh photo sources after saves and imports and restrict matches during indexing | Switch folders and disable search |
| M06 | Disable Rust-owned helpers even with the daemon offline and retain data | Stopped daemon and failed removal |
| M07 | Defer upgrades and rollback during turns, pending work or edits | Delayed reply, hidden draft, staged attachment, picture prompt, open Settings and installer locks |
| M08 | Remember failed routine activation and retry even with unchanged units | Failed enable, subsequent recovery and restart |
| M09 | Handle login, Bluetooth, battery and display triggers in the user session | Initial state, synthetic changes and repeat login suppression |
| M10 | Report missing and inactive jobs and recent failures in Setup and doctor | Failure, removed unit and recovery |
| M11 | Report committed settings promptly while slow activation continues | Delayed service manager and pending status |
| M12 | Validate local reminder instants and isolate bad older entries during synchronization | Spring gap, autumn ambiguity, recurrence and a later valid task |
| M13 | Keep unsaved picture prompts and session state in memory. Report deletion failures and retain the record for retry | Private previews, saved copies, restart, and independent chat and picture storage failures |
| M14 | Offer only text chats for Markdown | Picture-only, mixed and 200 recent pictures obscuring an older chat |
| M15 | Reclaim unreferenced undo backups after journal updates and bound retained bytes | Eviction, failed writes and oldest remaining undo |
| M16 | Give the field keyboard focus on a still panel. Open completed results on Enter despite a redundant edit timer | First press in virtual Plasma, quick correction, trailing space and pending lookup |
| M17 | Commit both layer transitions for a stationary Plasma button | Actual KWin stacking before, during and after Settings, with Native and Rivet |
| M18 | Report the ranked default separately from the configured order | Compare model list with an ordinary chat with ranking on and off |
| M19 | Reject oversized messages before dispatch, preserve drafts and separate dry-run instructions | Unicode limits in the daemon, app and panel |
| M20 | Expose provider stop conditions in the stream, CLI and UI | Partial answers for three provider protocols and an incomplete tool call |
| M21 | Store bounded replay events and recover older previews from complete messages | Single and multi-chunk answers, restart and Markdown export |
| M22 | Exclude cancelled occurrences from the active agenda | DAV fixture with confirmed and cancelled events |
| M23 | Report tool selection, successful execution and final completion independently | Scripted success, failed or missing tools and incomplete responses |

## Test coverage and maintainability

| ID | Change | Regression coverage |
|---|---|---|
| T01 | Share profile and calendar setup with visual checks. Reject unhealthy daemons and unexpected status or shape changes | Three profiles, 62 GETs each, and negative checks for a broken comparison |
| T02 | Inject public lookup fixtures only in the test harness | Optimized tests in a namespace with loopback only |
| T03 | Give the copy-mode fixture an explicit starting mode | Workspace tests under umasks 022 and 077 |
| T04 | Publish only pushed tags after checks for that commit and successful rehearsal of each archive | Workflow dependency assertions, deliberate test failure, mismatched manifests and local archive exercises |
| Q01 | Apply changes from the latest accepted profile outside the write and archive locks | Settings writes, imports, routine edits and retry after manager failure |
| Q02 | Use the typed settings defaults as the single source | Missing file, empty object, partial legacy profiles and reference fixtures |
| Q03 | Separate setup and tuning steps and use typed DAV and search result conversions | Local engine, calendar and title search tests |
| Q04 | Document implementation, fixture coverage, live checks and limits together | [Capabilities](CAPABILITIES.md), source inventory and delivery to two configured tool servers |

## Repeat the checks

Use a disposable home with private XDG directories and the prerequisites in
[Architecture](ARCHITECTURE.md#desktop-prototype-and-integration-tests).
Run the [workspace checks](../README.md#build-and-test), then the following
from the Rust checkout. The review runner exits unsuccessfully for both
reproduced bugs and inconclusive checks.

```sh
kde=../happy-bot-kde
build=${CARGO_TARGET_DIR:-target}
tests/release-offline.sh
python3 -IB tests/review/regression.py "$build/release/happy-bot-daemon"
python3 -IB tests/release-gate.py
python3 -IB -m unittest discover -s tests/wire
for profile in empty populated native; do
    tests/wire/compare.sh "$kde" "tests/visual/profiles/$profile.json"
done
tests/assistant/smoke.sh "$kde"
tests/assistant/smoke.sh "$kde" portable
tests/plasma/reference.sh "$kde"
QT_SCALE_FACTOR=2 tests/plasma/smoke.sh "$kde"
tests/plasma/runner.sh "$kde"
tests/desktop/floating-layer.sh "$build/debug" "$kde"
tests/plasma/panel-focus.sh "$build/debug" "$kde"
cargo build --release --workspace --locked
PROFILE=release desktop/build.sh -DCMAKE_REQUIRE_FIND_PACKAGE_KWayland=ON
archive=$(scripts/package.sh)
tests/install.sh "$archive"
```

The reference wizard fixture used to leave voice writes unanswered and
reuse a completed request for theme changes. The Rust harness acknowledges
queued writes and issues fresh reads in its temporary copy. It checks that
the second write waits. The original wizard assertions and checkout are
preserved. For sensor alerts the harness checks the Notifications shortcut
and runs the editing scenarios at their new location in System info.

The empty calendar, the updated Notifications page and **Start Happy Bot at
login**, moved from Appearance to a Startup section on Behaviour, intentionally
differ from KDE. The visual comparison still reports those differences.
For the other screens, compare the overlays
before interpreting small changes to live system readings or caret positions.
Local checks can verify job dependencies and failure propagation. Only a
hosted run can exercise the actual publisher.
