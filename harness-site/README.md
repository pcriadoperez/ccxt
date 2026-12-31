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

## The gallery

`js/gallery.js` lists the views: the use, the title, the text to paste, what is in it, whether there is a film, and whether it needs a newer app than the one offered for download. The pictures and films are in `media/gallery/`: `<id>.webp` (1920 x 1200), `<id>-s.webp` (880 x 550) and `<id>.mp4` (1280 x 800, 8 seconds, no sound).

They are the real app (version 0.4.0, commit 3575d6e) on 31 December 2026 with live OKX and KuCoin prices and paper money. The layouts, looks and windows were prepared for this page and put in place with the app's own tools; the chat replies are scripted. The film in the space view is NASA footage in the public domain, "SevenBillionDreams" at archive.org.

The texts to paste were tried in the real app on 31 December 2026, on paper money, each in a new workspace: all 12 came close to their picture with Claude Sonnet 5.6, GPT Luna and DeepSeek Flash in 0.4.0 (3575d6e; the DeepSeek departures board was still loading when photographed), and the 11 without video with Claude Sonnet in 0.3.0, the version offered here. Claude Haiku 5.5 missed one or two of 12. With the app fixes of 8be07e7 (after 0.4.0 above) Claude Sonnet, Claude Haiku and DeepSeek Flash each came close to all 12, and filled the window. Short sentences did not work: without colors, sizes and "fill the screen" the AI keeps the standard look and leaves empty space. Try a text again before changing it. The runner is `real.ts` in the project files, `website/gallery-source/`.

Do not call the app a "terminal" on this site: CCXT already has something by that name.
