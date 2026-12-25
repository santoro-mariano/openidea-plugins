# Rust Crate Manager

Crate Manager targets OpenIDEA plugin API `^1.24` on Linux, macOS and
Windows. The Rust backend runs inside OpenIDEA. Cargo is the only external
program it invokes. Install Cargo on the project host and make sure OpenIDEA
can find it on PATH.

Grant `project.read` and `process:cargo` to load the workspace. Cargo can
modify manifests and the lockfile when you apply a change. Allow
`net:crates.io` for search, details and update checks. Allow `project.write`
for manifest edits made by the plugin, including workspace declarations and
member inheritance, for Undo and for restoring files after a failed change.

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
While a cooldown is set, no change applies in one click: each one opens
[the review](#review-cargo-changes). A setting that cannot be read, such as a
malformed cutoff date, counts as set.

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

In **Workspace** or an individual package, click the **↑ version** beside the
crate name to update:

- A blue arrow is a compatible version and applies at once, unless
  [the review](#review-cargo-changes) opens first: several members share the
  `=` or `~` pin it replaces, a `[patch]` can replace the crate, or another
  entry of the crate is not sure to move with it.
- An amber arrow is a breaking version and opens the review first.

In a member view, an arrow on an inherited dependency can change the
[shared requirement](#install-and-inherit-dependencies) for other members too.

Hover over a dependency or focus it with the keyboard to reveal the trash
button. Removing always asks first. Select the crate name to see details or
choose between multiple declarations.
Choose a version to see its feature checkboxes. Dimmed features are already
enabled by the manifest or the selected defaults. Clear Default features to
choose those flags individually. A choice for an inherited dependency is
written to the member, not to the workspace declaration. Remove explicit
features in Cargo.toml.

## Install and inherit dependencies

In a workspace, **Direct** means the member declares the dependency itself.
**Workspace** means it inherits the root declaration. **Mixed** means the
declarations differ. Select a member to see its version and source.

**Install** pins the selected version directly in the selected members.
Open the arrow beside Install and choose **Inherit from workspace** to share
the version. This reuses an existing workspace requirement or adds the selected
version to the root manifest. Only the selected members opt in. Additional
features are declared on those members. Standalone packages have no arrow. A
member that already has the name from another source, in any section, cannot get
the crate from crates.io under it. Neither can a member that uses the name for
another crate in the section you install to.

Update adjusts the member requirement, preserving `=` and `~` pins. Members with
their own entry and members that inherit can be updated together when the shared
requirement allows the version. Remove affects only the selected members, but
Cargo also drops a workspace declaration that no member inherits any more.

Another entry of the crate can block the new version. The review then opens and
names it:

- An update, of members or of **Workspace**, also updates a member's own entry
  that uses a compatible version.
- An entry that is inherited, renamed or for one target stays as it is, and so
  does one on the major version you are leaving. If Cargo refuses the update,
  change that entry in the file the review names.
- An install changes no other entry. It only names the ones that block it.

A fork of the crate can also be in the workspace, from a folder, Git or another
registry. When its version fits the new requirement too, the panel moves the
crates.io package first. That is not possible while a member you did not select
stays on the old version and the entry you update has an `=` or `~` pin. The
review then says that Cargo may refuse. If that member has its own entry in the
same section, select it too. An inherited or renamed entry, or one in another
section, cannot be added that way. A dependency of another crate can also need
the old version. The review says so, and selecting more members does not help
then.

An entry whose range also allows an incompatible version, such as `>=1` or `*`,
can end on another version than the one you picked. The review then opens and
says that Cargo may move it. After the change, the footer names the version that
each moved member really got, or says that Cargo may have moved it when that is
not certain.

Updating an inherited dependency within the shared requirement leaves the root
manifest alone and changes Cargo.lock. A version outside it, from a member view
or **Workspace**, rewrites the requirement in the root manifest:

- Every member that inherits the dependency gets the new requirement.
- A member with its own entry keeps it, unless its requirement blocks the new
  version. Then it is updated too, after a review.
- An `=` pin stays a pin, and a `~` requirement stays a `~` requirement.

A newer compatible version outside an `=` or `~` requirement applies in one
click when one member inherits it and nothing else in
[the table](#review-cargo-changes) opens the review. The footer names the
members that move. When two or more members inherit it, the review opens first.
A breaking or older version always opens it. When you update or install a
version, the selected members get the one you picked, or the change fails. A
member that inherits an existing requirement gets a version that Cargo picks
within it. When no member inherits it yet and the crate is in use elsewhere, the
review says that Cargo may move those entries.

A `[patch]` that is only in Cargo's configuration file is not seen until
Cargo.lock lists it. If a member also names a folder of its own, or another
branch of the repository the patch uses, for a patched crate, the panel cannot
always tell which one Cargo uses. In both cases a change that does not reach the
version you picked fails, and your files are restored.

## Review Cargo changes

Compatible updates, new installs, feature changes and **Add to workspace** apply
in one click when nothing in the table below opens the review. The footer then
says what changed, and names the other members whose version changed. When the
panel cannot tell which version an entry has, it says that Cargo may have moved
the member.
Versions are compatible when they share a major version (for `0.x`, the minor;
for `0.0.x`, the patch).

OpenIDEA opens **Review Cargo changes** over the editor first in these cases.

| Change | Opens the review when |
| --- | --- |
| Removal | Always, from members or the workspace |
| Workspace members | Always |
| **Update all** | Always |
| New version | It is breaking or a pre-release |
| Older version | It goes back from the installed version, or from a compatible one in Cargo.lock |
| Install in a member without the crate | It would move another compatible version in Cargo.lock |
| Shared `=` or `~` requirement | The version is outside it, and two or more members inherit it |
| Patched crate | You install, inherit or update it, and `[patch]` in the root Cargo.toml names it or Cargo.lock lists the patch as unused. **Add to workspace** and **Apply features** still apply at once |
| Crate with a fork | The fork's version fits the new requirement, and a pin or a dependency of another crate can keep the old version in place |
| Entry you did not select | It blocks the new version, its range also allows an incompatible one, it does not use a crates.io package, or its installed version is not known |
| Requirement | The entry you change has a list, a wildcard or a `<` or `>` range, or you inherit a requirement that allows several incompatible versions, such as `0` |
| Setting a version | There is no Cargo.lock, or no single installed version from crates.io to replace |
| Any change | A [release cooldown](#release-cooldown) is set |

In the review, select a changed file to inspect the numbered diff. Green lines
with a plus sign are additions. Red lines with a minus sign are removals.
**Cancel**, Escape, and the window close button discard the preview. Confirming
writes the proposed manifest edits and runs Cargo when needed to resolve the
lockfile. A change that edits no manifest shows its Cargo commands, run with
`--dry-run`.

## If a change fails

The plugin puts back every file the change wrote, Cargo.lock included, and
shows the error. When every file is back, the panel says so. Otherwise the
message names what it could not put back:

- A file you edited by hand while the change ran, if Cargo was not writing it.
  Your edit stays.
- A file it cannot read or write, for example without `project.write`, or one
  that has unsaved edits in the editor.
- A Cargo.lock that did not exist before. It stays.

Do not edit Cargo.lock, or a manifest Cargo is writing, while a change runs.
The plugin cannot tell that edit from Cargo's own and overwrites it.

## Undo a change

After a change applies, **Undo** appears in the footer. It writes the earlier
text back to the manifests and Cargo.lock that the change touched. Cargo only
reads the workspace for this and changes none of its files. It covers only the
last change that applied, and works once. A failed change does not replace it.

Undo is refused, and writes nothing, if one of those files or Cargo.lock has
changed since or has unsaved edits.

If a change alters no file, the footer says **Nothing changed**. The change
before it can still be undone, and the footer names it when it knows it.

**Undo** is there again after the panel reloads, as long as the files are still
as the change left them.

The footer explains why when Undo is not offered for other reasons:

- The change created Cargo.lock.
- The before and after copies of the files exceed 4 MiB.
- The plugin could not save them.

[Back to the plugin catalog](../README.md)
