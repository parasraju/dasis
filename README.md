<div align="center">
  <img src="assets/logo.png" width="76" height="76" alt="">
  <h1>Dasis</h1>
  <p>Send files from your Windows PC to your iPhone over Wi-Fi.</p>
  <p><a href="LICENSE"><img alt="MIT License" src="https://img.shields.io/github/license/parasraju/dasis"></a></p>
  <p><a href="https://github.com/parasraju/dasis/releases/latest/download/dasis.exe">Download for Windows x64</a> · <a href="#share-a-file">Share a file</a> · <a href="#build-dasis">Build Dasis</a> · <a href="#troubleshoot-a-connection">Troubleshoot a connection</a></p>
  <img src="assets/desktop.png" width="552" alt="Dasis on Windows with a drop area and buttons to add files and start sharing">
  <img src="assets/phone.png" width="192" alt="The mobile download page with three sample files and a Download button for each file">
</div>

Dasis is a native Windows 11 app with a download page for Safari. The Windows app hosts the selected files for the current session. You need the app on your PC and the Camera and Safari apps already on your iPhone.

## Share a file

1. Connect your PC and iPhone to the same Wi-Fi network.
2. Open `dasis.exe`. Drop your files into the window or click **Add files**.
3. Click **Start sharing**. If Windows Firewall prompts you, allow access on your private network.
4. Scan the QR code with your iPhone Camera, then open the link in Safari. You can also open the link shown on your PC.
5. Tap **Download** beside a file. Open **Downloads** in the Files app to find it.
6. After the downloads finish, click **Stop sharing** or close Dasis.

Use Dasis on a trusted Wi-Fi network. Anyone who has the session link and can reach your PC can download the selected files while sharing is active.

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

The desktop app embeds the PNG assets at build time. After editing `assets/panel.svg`, export it as a transparent 1600 × 1000 PNG named `panel.png`. Keep the field outlines aligned with the 800 × 500 layout in `src/desktop.rs`. Export `assets/icon.svg` as `logo.png` at 192 × 192.

The Windows controls adapt the [shadcn/ui](https://ui.shadcn.com/) Select, Input and Button designs to Rust with native keyboard and clipboard support. See the [MIT license](licenses/shadcn.txt).

## License

The Dasis software is licensed under the [MIT License](LICENSE). Third-party notices remain in the `licenses/` directory.
