# CCXT App website

A static page: no build step and no dependencies. To see it, run `python3 -m http.server` in this folder.

- `index.html`, `site.css`: the page. Orange always means you, blue always means the AI.
- `js/`: one file per live section. Prices and AI replies in the demos are made up; the backtest is a real one on made-up prices.
- `js/venues-data.js`: exchanges and market types, taken from the `has` flags of CCXT 4.5.99.
- `media/film.mp4`: the recording of the real app.

Downloads (`APPS` in `js/main.js`) are a team preview, all built from commit 48350fde of the app: Mac and Windows download at once, Android offers the APK, iPhone says "coming soon". `worker.js` serves them from parts of 24 MB, which are not in this folder. To replace a file, split the new one into `/parts/<name>.0`, `.1` and so on, upload the parts with the site, and change its size in `worker.js`.

SHA-256:

- `CCXT-App-Mac.dmg`: `8aaeb5737a06526a18c2a3ccdd40faba0fab99ca979819083c91f5cf3a6dd9a7`
- `CCXT-App-Windows.exe`: `4af047bf5cc04f89d15320a5ca0bf3d5885be5d903431ab4120ccc42743c7595`
- `CCXT-App-Android.apk`: `cfdd81fba7bdf60a8e3c65c5a6756998cc44b20975523ac7510e01347b41c185`

Before going public: signed and notarized files, real store links, and GitHub links that lead to the app.

Review copy: https://ccxt-app.pablo-18c.workers.dev (Cloudflare Worker `ccxt-app`, hidden from search engines by the `robots` tag and a header). `media/ai/` holds logos from [Lobe Icons](https://github.com/lobehub/lobe-icons) (MIT); the marks belong to their owners.
