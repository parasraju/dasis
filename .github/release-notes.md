Dasis v0.2.0 introduces two-way file sharing and a sharper Windows experience.

## What's new

- **Phone to PC:** opt in to receive files directly from your phone's browser, even without selecting PC files first. Open the session's received folder from Dasis.
- **File priorities:** assign High, Medium or Low priority to each file. Download next and sequential uploads follow priority order, preserving selection order for ties.
- **More reliable transfers:** streaming uploads, upload progress and retry, duplicate filename protection, and incomplete-transfer cleanup.
- **A cleaner desktop:** mascot download icon, native high-DPI rendering, anti-aliased controls, a compact neutral Receive from phone button, no white title bar and no drop-zone hover flicker.
- **Transparent QR presentation:** dark modules appear directly over the artwork, retaining a scan-safe quiet zone.
- **Updated documentation:** fresh Windows and mobile screenshots aligned side by side, with instructions for both transfer directions.

## Download and use

Download `dasis.exe` below and open it on Windows 11 x64. No installer, Rust setup, account or phone app is required. The executable is unsigned.

1. Connect both devices to the same trusted Wi-Fi network.
2. Add PC files, or enable **Receive from phone**, then click **Start sharing**.
3. Scan the QR code with your phone camera. Download files or use **Send to PC** if reception is enabled.
4. Click **Stop sharing** when finished.

The session uses HTTP, not HTTPS. Anyone on the network with the active link can download selected files or, if enabled, send files to the PC. Share the QR or link only with trusted people. Upload limits are 512 MiB per file, 100 files and 2 GiB per session.

Verify the executable with PowerShell: `Get-FileHash .\dasis.exe -Algorithm SHA256` and compare it with `SHA256SUMS.txt`.

See [PR #5](https://github.com/parasraju/dasis/pull/5) for the reviewed changes.
