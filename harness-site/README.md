# CCXT App website

A static page: no build step and no dependencies. To see it, run `python3 -m http.server` in this folder.

- `index.html`, `site.css`: the page. Orange always means you, blue always means the AI.
- `js/`: one file per live section. Prices and AI replies in the demos are made up; the backtest is a real one on made-up prices.
- `js/venues-data.js`: exchanges and market types, taken from the `has` flags of CCXT 4.5.99.
- `media/film.mp4`: the recording of the real app.

Before going live: point the download and store buttons (`js/main.js`) and the GitHub links at real addresses.

Review copy: https://ccxt-app.pablo-18c.workers.dev (Cloudflare Worker `ccxt-app`, `worker.js` runs only for the film, hidden from search engines by the `robots` tag and a header). `media/ai/` holds logos from [Lobe Icons](https://github.com/lobehub/lobe-icons) (MIT); the marks belong to their owners.
