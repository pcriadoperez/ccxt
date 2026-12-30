# Phone demo video

Records the desktop app and the iPhone app side by side: scanning the code, a desk built from the phone, chat in both directions, and a paper order.

```bash
npm ci
demo/phone/run.sh ~/Movies   # writes demo.mp4 there; the default is release/phone-demo
```

It needs a Mac with Xcode, `ffmpeg`, and a browser for the captions: `npx playwright-core install chromium-headless-shell`, or `CHROME=<path>`. `DEVICE` names another simulator than iPhone 17, which must not be running. `PACKAGES=<folder>` reuses Swift packages that are already downloaded.

- `run.sh` builds a changed copy in a temporary folder, records and cleans up. The app itself and its data are not touched.
- `app.patch` holds the changes for the copy. The simulator has no camera, so the phone reads the code from a picture of the desktop window, marked "Simulated camera". A script does the taps. The code carries no network addresses and the computer is called "My computer", so the video can be shared. When these files change, the patch may need an update.
- `record.mts` is the story: the steps, and the AI's scripted replies.
- `compose.mjs` holds the captions and the layout.

Prices are live, money is paper, and both sides are recorded at the same time and shown at their real speed. The line at the bottom of the video says what is simulated. Keep it there.
