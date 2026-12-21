# Rust Crate Manager

Crate Manager targets OpenIDEA plugin API `^1.24` on Linux, macOS and
Windows. The Rust backend runs inside OpenIDEA. Cargo is the only external
program it invokes. Install Cargo on the project host and make sure OpenIDEA
can find it on PATH.

Grant `project.read` and `process:cargo` to load the workspace. Cargo can
modify manifests and the lockfile when you confirm a command. Allow
`net:crates.io` for search, details and update checks. Allow `project.write`
for confirmed manifest edits made by the plugin, including workspace
declarations and member inheritance.

## Authors and publishers

The **Info** tab shows **Authors** when Cargo has author names for the
selected source and version. **Published by** identifies the crates.io
account that published that release. Missing fields and email addresses
are hidden. Neither Info field requires an additional request.

## Workspace dependencies

**Workspace** lists root `[workspace.dependencies]` declarations, including
unused ones. In **Members**, toggle cards to add or remove inheritance.
**Review changes** shows the manifest diff before you apply it. **Reset**
discards pending changes. Removing the last member keeps the shared declaration.
Direct dependencies, aliases of the same package, optional dependencies,
build and dev dependencies, and target-specific entries stay read-only here.
**Add to workspace** declares a dependency in the root manifest only.
**Remove from workspace** previews the root declaration and every inherited
use it will remove. Independent direct dependencies stay in place. Review
the affected members and manifest diff, then confirm or cancel. Cargo may
update the shared lockfile after confirmation.

## Search crates.io

Choose **All members** for a combined view or select one package to manage
its dependencies. Typing filters the list immediately. After a 350 ms pause,
the panel sends the search text to crates.io. Press Enter to
run it immediately. Combine filters in any order, for example
`embassy category:embedded category:no-std keyword:async`. Each plain word
or `name:` value must occur in the crate name. Every keyword and category
must match. Use up to five distinct keywords and five categories.
Clicking a category below the description adds it to the current search.
Scroll toward the end of **Available** to load more results in batches of
25. The panel keeps nearby rows rendered and remembers loaded results as
you scroll back. After three more pages without a visible match, choose
**Load more** to keep searching. **Retry search** retries a failed page
without clearing earlier results.

## Registry access

Opening or refreshing the panel loads popular
crates and checks direct crates.io dependency names for newer stable versions.
Offline, the panel still shows local declarations. The transitive graph
requires resolved Cargo metadata.

## Release cooldown

In **Settings → Plugins → Rust Crate Manager**, choose a **Release cooldown**
and refresh the Crates panel. **Off** is the default. **Minimum age** counts
full 24-hour periods (seven by default). **Fixed cutoff date** includes the
entire selected UTC day. Search and update suggestions check crates.io release
histories when the summary alone cannot establish eligibility. The version
picker keeps installed releases visible. Releases with missing dates are
otherwise hidden. **Update all** is disabled while filtering. This filters
suggestions only. Cargo can still resolve newer versions, including transitive
dependencies, so review the proposed changes before applying them.

When Cargo resolves a version, the dependency list shows that version even
during a cooldown. The workspace header also shows the declared requirement.
Available updates sort by the publication date of the installed release,
oldest first. Crate Manager requests release histories for updatable crates
in the background. Updates with unknown dates follow the dated updates.

## Security advisories

When the panel opens or refreshes, it checks Cargo.lock with the project
host’s optional `cargo-audit` and local RustSec advisory database. The check
does not fetch advisories or check for yanked crates. Hover over a red **!**
to see the affected installed version, advisory ID and title. Only matching
crates.io releases are flagged. **RustSec · unavailable** means the check
could not run or return a usable report. Results depend on the local database
and audit configuration. Keep the advisory database up to date separately.

## Update and remove dependencies

**Update all** previews compatible updates for the visible crates with up
arrows. Search or select a member to narrow the list. Cargo respects existing
version requirements, so pinned versions may stay unchanged. Applying the
preview updates Cargo.lock, which can affect other workspace members.

In **Workspace** or an individual package, click the blue **↑ version**
beside the crate name to preview an update. Hover over a dependency or focus it with the keyboard
to reveal the trash button. Both actions require confirmation. Select the
crate name to review details or choose between multiple declarations.
Choose a version to see its feature checkboxes. Dimmed features are already
enabled by the manifest or the selected defaults. Clear Default features to
choose those flags individually. Remove explicit features in Cargo.toml.

## Install and inherit dependencies

In a workspace, **Direct** means the member declares the dependency itself.
**Workspace** means it inherits the root declaration. **Mixed** means the
declarations differ. Select a member to see its version and source.

**Install** pins the selected version directly in the selected members.
Open the arrow beside Install and choose **Inherit from workspace** to share
the version. This reuses an existing workspace requirement or adds the selected
version to the root manifest. Only the selected members opt in. Additional
features are declared on those members. Standalone packages have no arrow.

Update adjusts the member requirement, preserving exact pins. For inherited
dependencies it updates the workspace lockfile within the shared requirement.
Change shared requirements in the root manifest. Remove affects only the
selected members.

## Review Cargo changes

OpenIDEA opens **Review Cargo changes** over the editor. Select a changed
file to inspect the numbered diff. Green lines with a plus sign are additions.
Red lines with a minus sign are removals. **Cancel**, Escape, and the window
close button discard the preview. Confirming writes the proposed manifest
edits and runs Cargo when needed to resolve the lockfile.
If Cargo fails, the plugin restores those manifest edits unless the files
changed again. Other actions preview Cargo commands with `--dry-run`.
Apply runs those commands in sequence. Earlier commands can succeed even if
a later one fails. Review the diff before retrying.

[Back to the plugin catalog](../README.md)
