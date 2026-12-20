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

Build both tool windows with `make panels`. Link each folder with
`openidea-plugin link plugins/electronics` and `openidea-plugin link plugins/crates`,
then refresh Settings → Plugins. The unsigned packages are
`target/electronics.oiplugin` and `target/crates.oiplugin`.

Open a trusted project at its root. For the crate manager, use the Cargo
package or workspace root. Review the project and save edits first.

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

## Automatic GitHub releases

After checks pass on a push to `main`, Release-plz prepares versions and
changelogs for changed plugins. Shared panel code affects both panels.
The parser and native helper receive tags, with their changes included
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
