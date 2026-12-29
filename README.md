<div align="center">
  <img src="assets/logo.png" width="76" height="76" alt="">
  <h1>Dasis</h1>
  <p>Share files between your Windows PC and your phone over Wi-Fi.</p>
  <p><a href="LICENSE"><img alt="MIT License" src="https://img.shields.io/github/license/parasraju/dasis"></a></p>
  <p><a href="https://github.com/parasraju/dasis/releases/latest/download/dasis.exe">Download for Windows x64</a> · <a href="#pc-to-phone">PC to phone</a> · <a href="#phone-to-pc">Phone to PC</a> · <a href="#build-dasis">Build Dasis</a> · <a href="#troubleshoot-a-connection">Troubleshoot a connection</a></p>
  <table>
    <tr><td align="center">
      <a href="assets/desktop.png"><img src="assets/desktop.png" width="76%" align="top" alt="Dasis on Windows with file priorities and the Receive from phone switch"></a>
      <a href="assets/phone.png"><img src="assets/phone.png" width="21.95%" align="top" alt="The phone page with priority-ordered downloads and the Send to PC form"></a>
    </td></tr>
  </table>
</div>

Dasis runs on Windows 11 and uses your phone's browser. Connect both devices to the same trusted Wi-Fi network. You don't need an account or a phone app.

## What's new in v0.2.0

- **Two-way sharing:** send files from your phone to your PC, including receive-only sessions.
- **File priorities:** set High, Medium or Low to control download and upload order.
- **Refined Windows UI:** mascot icon, sharper high-DPI rendering, compact neutral controls, static drop zone and a clean title bar.
- **Cleaner QR:** scan the code directly over the artwork, without a white panel.

[Read the full v0.2.0 release notes](https://github.com/parasraju/dasis/releases/tag/v0.2.0).

## PC to phone

1. Open `dasis.exe`. Drop files into the window or click **Add files**.
2. To put a file first, select its row and click the **Priority** button until it shows **Priority: High**. New files start at **Medium**. Files appear in High, Medium, Low order; ties keep the order you added them.
3. Click **Start sharing**. If Windows Firewall asks, allow access on your private network only.
4. Scan the QR code with your phone camera or open the session link in your browser. On an iPhone, tap the mascot **Download** button beside a file in Safari or tap **Download next** to request the next file in priority order that you have not yet requested on this page. Requests are tracked, not download completion; check the downloaded files in the browser or Files app. Nothing downloads automatically.
5. Click **Stop sharing** or close Dasis when you're done.

## Phone to PC

1. On the PC, click **Receive from phone: Off** to turn it **On**, then **Start sharing**. You don't need to add a PC file unless you also want to share one.
2. Open the QR link on your phone. Under **Send to PC**, choose your files. Set each file's priority if needed, tap **Send files**, and keep the page open. The phone sends one file at a time, High first; ties keep selection order.
3. On the PC, click **Open received folder**. Each session has its own folder under `%USERPROFILE%\Dasis Received`. If two files have the same name, both are kept. Stopping the session keeps completed files and turns phone uploads off again.

The PC accepts up to **512 MiB per file**, **100 files** and **2 GiB total per session**. If a connection drops, check the received folder before tapping **Retry remaining**.

The link uses HTTP, not HTTPS. Anyone who can reach the PC and has the active link can download the files you selected and, if you enabled phone uploads, send files to the PC. Only share the QR code or link with people you trust.

## Build Dasis

On Windows, open PowerShell in the repository. Install Rust and the Windows linker for your Rust toolchain, then run the release build.

```powershell
cargo build --release --locked
```

If you use MinGW with the Rust Windows GNU toolchain, run this command instead.

```powershell
cargo +stable-x86_64-pc-windows-gnu build --release --locked
```

Launch `target\release\dasis.exe`. You can move the executable to another folder and run it without Rust installed.

## Troubleshoot a connection

- **Safari can't open the link.** Check that both devices are on the same network. Some guest networks block connections between devices.
- **Your PC has a VPN or multiple adapters.** Stop sharing, choose your Wi-Fi IPv4 address under **Local address**, then start sharing again.
- **The link worked earlier.** Start a new session in Dasis and scan its new QR code.

## UI assets

The desktop app embeds the PNG assets at build time. After editing `assets/panel.svg`, export it as a transparent 1600 × 1000 PNG named `panel.png`. Keep the field outlines aligned with the 800 × 500 layout in `src/desktop.rs`. The Windows and phone interfaces share the mascot-face icon in `assets/logo.png`.

The Windows controls adapt the [shadcn/ui](https://ui.shadcn.com/) Select, Input and Button designs to Rust with native keyboard and clipboard support. See the [MIT license](licenses/shadcn.txt).

## License

The Dasis software is licensed under the [MIT License](LICENSE). Third-party notices remain in the `licenses/` directory.
