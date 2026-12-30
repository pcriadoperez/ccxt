# Format of custom panels: the render function and the desk object

A panel is plain JavaScript that defines `function render(desk)` and returns what to draw. The app calls it about twice a second with fresh data. It cannot use the network, timers, HTML or `require`. Use it only for something the built-in widgets cannot show.

## Data, from the desk object

Each call returns the newest value at once, or `null` until the first one arrives, so always handle `null`.

- `desk.ticker(exchange, symbol)`: `{ last, bid, ask, changePct, volumeUsd }`. `desk.book(exchange, symbol)`: `{ bids: [[price, amount]], asks }`. `desk.candles(exchange, symbol, timeframe)`: `[[time, open, high, low, close, volume]]`.
- `desk.arbitrage({ symbols, exchanges, sizeUsd })`, `desk.funding({ exchanges, symbols })`.
- `desk.accounts()`, `desk.orders()`, `desk.strategies()`, `desk.metricHistory(strategyId)` as `[[time, { name: value }]]`.
- `desk.state` is an object that survives between calls. `desk.now` is the time in ms. The helpers from "strategy-code" (`sma`, `rsi`, ...) work here too.

## What to draw

- `desk.col(...items)`, `desk.row(...items)`: the first argument may be options `{ gap, grow, align: 'end' | 'center' | 'between' }`. Strings become text.
- `desk.text(value, { size, color, bold })`, `desk.title(value)`. Colors are names: `up`, `down`, `muted`, `accent`, `text`. They follow the app's look.
- `desk.table(['Market', 'Price'], rows)`: a cell is text, or `{ text, color }`.
- `desk.line([[x, y], ...], { height })`, or `[{ points, color }]` for several lines. `desk.bar(share, { color })` fills from 0 to 1.
- `desk.input(name, { value, placeholder })`, read with `desk.value(name)` inside a button.
- `desk.button(label, () => { ... }, { primary })`. Inside it, `desk.order({ account, symbol, side, type, amount, price })` asks the user in the app before anything is sent.
- `desk.number(value, digits)` formats a number.

## Example

```js
function render(desk) {
  const a = desk.ticker('coinbase', 'BTC/USD'), b = desk.ticker('okx', 'BTC/USDT');
  if (!a || !b) return desk.text('Waiting for prices', { color: 'muted' });
  const bps = (a.last / b.last - 1) * 10000;
  const points = desk.state.points = (desk.state.points || []).concat([[desk.now, bps]]).slice(-600);
  return desk.col(
    desk.title('BTC premium, Coinbase over OKX'),
    desk.text(desk.number(bps, 1) + ' bps', { size: 26, color: bps >= 0 ? 'up' : 'down' }),
    desk.line(points, { height: 140 }),
  );
}
```
