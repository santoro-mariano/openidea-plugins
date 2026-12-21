# Board Console

Board Console uses a native Rust helper for USB discovery, serial I/O,
Cargo builds and uploads. On Linux x86-64, `make electronics` builds
`target/release/openidea-board-helper` and embeds it in the plugin.
Existing approved helpers on PATH still work.

## Set up the helper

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

## Serial monitor

Choose a USB serial port and baud rate to use the monitor without
an upload tool or a Cargo project. Press Enter to send a line.

## Upload firmware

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
settings in the confirmation dialog. Board Console pauses the monitor during
upload and reconnects only if the original serial ID is unique.

[Back to the plugin catalog](../README.md)
