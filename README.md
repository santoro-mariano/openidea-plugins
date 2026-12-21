# OpenIDEA plugins

## PIO Assembly

Open a Raspberry Pi `.pio` file to highlight instructions, directives, registers,
labels, constants, and comments. The plugin runs locally in OpenIDEA and
requests no extra permissions.

- After `set `, completion offers destinations. After `set x, `, it offers constants.
- After `jmp x-- `, completion includes labels from the current program.
  Go to Definition follows the same scope, even when two programs use the same label.
- Hover over an instruction to see what it does and how many cycles it takes
  with a literal delay. The count excludes stalls.
- Diagnostics flag duplicate symbols, unknown jump targets, invalid SET
  destinations, and some literal values that exceed the available bits.

The analyzer handles incomplete files. It leaves expression evaluation and
full instruction validation to your assembler. It skips embedded SDK blocks.

## Install

Download the signed `.oiplugin` file from the
[PIO Assembly release](https://github.com/santoro-mariano/openidea-plugins/releases/tag/pio-assembly-v0.1.0).
In OpenIDEA, open **Settings → Plugins → Install Plugin from Package File…**
and select the downloaded file. Open a `.pio` file to activate the plugin.

PIO Assembly requires plugin API 1.24 and was tested with OpenIDEA 0.1.61.
It runs locally without network, process, or file system permissions.

## Development builds

For a new plugin, start with the [Graphite Marketplace icon guide and SVG template](branding/README.md).

Build all three tool windows with `make panels`. Link the desired folder with
`openidea-plugin link plugins/electronics`, `openidea-plugin link plugins/crates`, or
`openidea-plugin link plugins/profiler`,
then refresh Settings → Plugins. The unsigned packages are
`target/electronics.oiplugin`, `target/crates.oiplugin`, and `target/profiler.oiplugin`.

Open a trusted project at its root. For the crate manager, use the Cargo
package or workspace root. Review the project and save edits first.

### Rust Profiler

Rust Profiler supports Linux x64 (GNU), Windows x64 (MSVC), and macOS
on Intel and Apple Silicon. CI tests each helper on its native runner and
bundles all four in one plugin. For local development, `make profiler`
packages only the build host's helper.

Open the chart icon on the upper right sidebar in a trusted Cargo workspace.
The panel uses `project.read` to keep the session tied to that workspace.

1. If you see **Update helper**, click it to enable live build output.
   Setup recognizes a matching installed helper on all supported platforms.
   If the host is unclear, choose the OS and processor where Cargo runs.
   On Linux and macOS,
   allow `process:chmod` in **Permissions**. Click **Install helper** and
   confirm the private path. Revoke chmod afterward if granted.
2. Click **Copy path**, then **Open Permissions**. Under
   `process:openidea-rust-profiler`, click **Choose executable…**, paste the
   path and confirm. Return to the panel and click **Check connection**.
   Both process permissions are high risk. The helper runs Cargo
   metadata to list binaries, then builds and runs the selected program
   only after confirmation. Use projects you trust.
3. Choose a package and binary, then click **Profile Rust**. The helper
   builds a release binary for the helper’s native target and launches it
   from the workspace root. This can download dependencies and update
   Cargo.lock. It bypasses Cargo runners and requires no app instrumentation.
   The panel shows elapsed time and the latest Cargo messages while compiling.
   On failure the log stays visible. On launch the live charts take its place.

The graphs sample only the launched process every 250 ms. Resident memory
includes code and mapped pages. Peak is the highest sampled value. CPU
usage counts 100% per core. Hover to inspect a sample or pause the chart
while recording continues. The panel keeps up to five minutes of readings
after exit. **Stop** terminates the active build or app using a Unix process group or a Windows job object.

This prototype targets noninteractive apps without arguments. It discards
application output and does not attach to IDE Run or Debug sessions.
Very short runs may finish before a CPU reading. It cannot profile firmware
on a connected board.

### Board Console

Board Console uses a native Rust helper for USB discovery, serial I/O,
Cargo builds and uploads. On Linux x86-64, `make electronics` builds
`target/release/openidea-board-helper` and embeds it in the plugin.
Existing approved helpers on PATH still work.

If the helper fails to start, the plugin still lists the five upload tools.
It previews matching firmware files and Arduino sketches at the project
root and one folder below, plus environments from platformio.ini.
This preview uses the IDE project index and may omit ignored files.
Refresh after setup to check installed tools, Cargo targets and devices.

If the helper cannot start on a local Linux x86-64 project host, open
Board Console in a trusted project and follow these steps.

1. Open **Permissions** and allow the optional `process:chmod` permission.
   This is a high-risk process grant. Setup uses it to make the private
   helper executable by its owner.
2. Click **Install helper** and confirm the destination. Board Console
   writes the bundled binary to its private directory and checks its bytes.
3. Copy the displayed path. In **Permissions**, use **Choose executable…**
   under `process:openidea-board-helper` and approve that file.
4. Revoke `process:chmod` and click **Refresh** in Board Console.

Setup does not change PATH or install vendor tools. If you already installed
a helper, skip installation and use **Choose executable…** to approve it.
Approve the executable again after replacing it.

Choose a USB serial port and baud rate to use the monitor without
an upload tool or a Cargo project. Press Enter to send a line.

Choose an upload tool, a target and a device. The panel checks which tools
are on the project machine's PATH. It looks for firmware and sketches in the
project root and one directory below it.

| Tool | Target | Device |
| --- | --- | --- |
| picotool | Cargo binary, ELF or UF2 | RP2040 or RP2350 in BOOTSEL mode |
| espflash | Cargo binary or ELF | ESP32 family USB serial port |
| Arduino CLI | Sketch (.ino) and installed board ID such as `arduino:avr:uno` | Serial port |
| PlatformIO | Environment in `platformio.ini` | Serial upload port |
| dfu-util | DFU image (.dfu) and alternate setting | USB device in DFU mode |

Cargo builds use `cargo build --locked`. Configure a matching target for your
board. Pico ELF uploads use the project's `picotool load` settings when
configured. Board Console reads the saved `.cargo/config.toml` and passes
only update, verify, execute and ELF settings to the bundled helper. The
helper supplies the selected device address. UF2 uploads always use
verify and execute. Update the plugin before replacing a standalone helper,
since older plugins cannot send the required Pico ELF settings.

For Arduino and PlatformIO, set up the board platform first.

Refresh after connecting a board. Verify the target, device and upload
settings in the confirmation dialog. The toolkit pauses the monitor during
upload and reconnects only if the original serial ID is unique.

### Rust Crate Manager

Crate Manager targets OpenIDEA plugin API `^1.24` on Linux, macOS and
Windows. The Rust backend runs inside OpenIDEA. Cargo is the only external
program it invokes. Install Cargo on the project host and make sure OpenIDEA
can find it on PATH.

Grant `project.read` and `process:cargo` to load the workspace. Cargo can
modify manifests and the lockfile when you confirm a command. Allow
`net:crates.io` for search, details and update checks. Allow `project.write`
for confirmed manifest edits made by the plugin, including workspace
declarations and member inheritance.

The **Info** tab shows **Authors** when Cargo has author names for the
selected source and version. **Published by** identifies the crates.io
account that published that release. Missing fields and email addresses
are hidden. Neither Info field requires an additional request.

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
Opening or refreshing the panel loads popular
crates and checks direct crates.io dependency names for newer stable versions.
Offline, the panel still shows local declarations. The transitive graph
requires resolved Cargo metadata.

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

When the panel opens or refreshes, it checks Cargo.lock with the project
host’s optional `cargo-audit` and local RustSec advisory database. The check
does not fetch advisories or check for yanked crates. Hover over a red **!**
to see the affected installed version, advisory ID and title. Only matching
crates.io releases are flagged. **RustSec · unavailable** means the check
could not run or return a usable report. Results depend on the local database
and audit configuration. Keep the advisory database up to date separately.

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

OpenIDEA opens **Review Cargo changes** over the editor. Select a changed
file to inspect the numbered diff. Green lines with a plus sign are additions.
Red lines with a minus sign are removals. **Cancel**, Escape, and the window
close button discard the preview. Confirming writes the proposed manifest
edits and runs Cargo when needed to resolve the lockfile.
If Cargo fails, the plugin restores those manifest edits unless the files
changed again. Other actions preview Cargo commands with `--dry-run`.
Apply runs those commands in sequence. Earlier commands can succeed even if
a later one fails. Review the diff before retrying.

## Build

Use Rust with Clippy and rustfmt, Python 3.11 or newer, Node.js, Make, zip, and unzip. Run from the repository root.

```sh
rustup target add wasm32-wasip2
make check pio
```

The package lands in `target/pio.oiplugin`. To work on the plugin locally,
link the built folder with `openidea-plugin link plugins/pio` and refresh
Settings → Plugins. After editing, run `make pio` and refresh again.

Each plugin has its own folder under `plugins/`. The PIO analyzer in
`crates/pio-parser/` works independently of the editor. The adapter converts
its byte ranges to UTF-16 positions for OpenIDEA editor requests.

## What's New in OpenIDEA

Each plugin keeps its own `CHANGELOG.md`. Start a new plugin with a section
for its first version, such as `## [0.1.0]`. For later releases, write the
user-facing changes under `## [Unreleased]` with `###` subheadings. Include
all changes for that plugin because these notes replace the generated
commit summary during automatic release preparation. Leave the section
empty to use the generated summary.

The Make targets extract the version in `plugin.toml` into
`dist/whats-new.md` and bundle it with the plugin. Linked builds also show
pending notes under **In development**. To preview the result, rebuild
the plugin, refresh **Settings → Plugins**, and select **What's New**.

## Automatic GitHub releases

After checks pass on a push to `main`, Release-plz prepares versions and
changelogs for changed plugins. Shared styles affect all three panels.
The parser and Board Console helper receive tags, with their changes included
in the corresponding plugin releases. The job signs and verifies the
OpenIDEA packages before pushing signed version commits and tags together.
Pull requests only run checks. Marketplace submissions are separate.

The `release` environment allows only the `main` branch. It holds
`OPENIDEA_PUBLISHER_KEY` for packages and `RELEASE_SIGNING_KEY` for Git
and the Linux helper. Verify the helper from its release directory with

```sh
ssh-keygen -Y verify -f /path/to/tools/release-signers -I '41898282+github-actions[bot]@users.noreply.github.com' -n file -s openidea-board-helper-linux-x86_64.sig < openidea-board-helper-linux-x86_64
```

If publication stops after the tag push, run **Check and package** manually
on `main` while the tagged commit is still current. The job skips published
versions and resumes incomplete releases.

## Preview a release locally

Use [Release-plz 0.5.0](https://github.com/release-plz/release-plz/releases/tag/release-plz-v0.5.0)
on your PATH or at `target/release-tools/release-plz`. Sign in to the GitHub
CLI and enable Git tag signing. Start from a clean checkout with full Git
history and tags.

```sh
make release-prepare
make check pio
make release-dry-run
```

The first command updates Cargo versions, the lockfile and each affected
plugin's changelog. It copies each plugin's Cargo version into its
`plugin.toml`. Review the changes, including any new changelog files.
The dry run previews tags and GitHub Releases without pushing anything.
Neither target publishes to crates.io.

Each plugin declares its own Cargo version. Opt new plugins into
`release-plz.toml` and list shared crates in `changelog_include`.
Local packages built with Make are unsigned. Push the source changes to
`main` and let the workflow prepare the release metadata and signed assets.

## License

[MIT](LICENSE)
