# Start here — Aureal Watermark 0.2.8

This archive contains the universal CLI (`aureal-watermark.cjs`), the offline Studio,
the documentation, and the licence texts. Audio processing runs on your machine and
needs no network connection.

## 1. Check the archive

Verify the SHA-256 of the ZIP against the `.sha256` file published beside it on the
pricing page before you unzip it.

## 2. Requirements

- Node.js 18 or newer (`node --version`).
- Optional: `ffmpeg` on your PATH for MP3, FLAC, AAC, M4A, OGG and AIFF input/output.

## 3. Run it

Unzip anywhere, then from that folder:

```bash
node aureal-watermark.cjs version
node aureal-watermark.cjs --help
node aureal-watermark.cjs gui
```

`gui` opens the offline Studio in your browser. The same Studio is hosted at
https://aureal.kellersystems.dev/studio.

## 4. Activate your licence key

Your key is emailed by Polar immediately after payment. Without a key the software
runs in Community Evaluation mode (PolyForm Noncommercial 1.0.0): personal, academic
and evaluation use only. Commercial releases, label promo pools and commercial
pipelines require an active licence.

```bash
node aureal-watermark.cjs license <YOUR-KEY>   # activate
node aureal-watermark.cjs license              # show status
node aureal-watermark.cjs license --remove     # deactivate this machine
```

In the Studio, click the licence badge in the header and paste the key.

Activation contacts Polar.sh once. The licence is cached locally
(`~/.aureal/license.json` on CLI, browser storage in the Studio) and revalidated
every 7 days; audio processing never contacts the network.

## 5. Support and refunds

- Refunds: 14 days, terms in `legal/terms.html`.
- Licence or activation problems: business@kellersystems.dev with your Polar order
  reference.
- Documentation: `docs/` in this archive, or https://aureal.kellersystems.dev/docs
