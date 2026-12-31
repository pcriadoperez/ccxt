# CCXT App website

A static page: no build step and no dependencies. To see it, run `python3 -m http.server` in this folder.

- `index.html`, `site.css`: the page. Orange always means you, blue always means the AI.
- `js/`: one file per live section. Prices and AI replies in the demos are made up; the backtest is a real one on made-up prices.
- `js/venues-data.js`: exchanges and market types, taken from the `has` flags of CCXT 4.5.99.
- `media/film.mp4`: the recording of the real app.

Downloads (`APPS` in `js/main.js`) are a team preview, all built from commit 7671dd9b (version 0.3.0) of the app: Mac and Windows download at once, Android offers the APK, iPhone says "coming soon". `worker.js` serves them from parts of 24 MB, which are not in this folder. To replace a file, split the new one into `/parts/<name>.0`, `.1` and so on, upload the parts with the site, and change its size in `worker.js`.

SHA-256:

- `CCXT-App-Mac.dmg`: `2b4065a259526113168ef0d89fb719227eb8ae97279bb64783f7ebfe5080b066`
- `CCXT-App-Windows.exe`: `08d0fa1f0dbdd63281f212b2c2667a0284231695dd231e21f6a5c159c328bde0`
- `CCXT-App-Android.apk`: `cde9443b9ff698b503ce4721eaf3c4564bcf093f1ef57c16ecd23773eb41beeb`

Before going public: signed and notarized files, real store links, and GitHub links that lead to the app.

Review copy: https://ccxt-app.pablo-18c.workers.dev (Cloudflare Worker `ccxt-app`, hidden from search engines by the `robots` tag and a header). `media/ai/` holds logos from [Lobe Icons](https://github.com/lobehub/lobe-icons) (MIT); the marks belong to their owners.
