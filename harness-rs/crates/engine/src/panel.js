;(() => {
  const draw = typeof render === 'function' ? render : undefined;
  const parse = JSON.parse, text = JSON.stringify;
  let feeds = {}, answers = {}, wants = [], questions = [], actions = [], orders = [], values = {}, state = {}, size = 0;
  const node = (t, props, children) => { if (++size > 3000) throw new Error('A panel can show at most 3000 elements'); return { t, ...props, children }; };
  const kids = (list) => list.flat(Infinity).filter((c) => c !== null && c !== undefined && c !== false).map((c) => typeof c === 'object' ? c : node('text', { text: String(c) }));
  const feed = (kind) => (exchange, symbol, timeframe) => {
    const topic = [kind, exchange, symbol].concat(kind === 'candles' ? [timeframe || '1m'] : []).join('|');
    if (!wants.includes(topic)) wants.push(topic);
    return feeds[topic] ?? null;
  };
  const ask = (method) => (args) => {
    const key = method + text(args ?? null);
    if (!questions.some((q) => q.key === key)) questions.push({ key, method, args: args ?? null });
    return answers[key] ?? null;
  };
  const props = (first) => first && typeof first === 'object' && !Array.isArray(first) && !first.t;
  const box = (t) => (...list) => { const p = props(list[0]) ? list.shift() : {}; return node(t, { gap: p.gap, grow: p.grow, align: p.align }, kids(list)); };
  const desk = {
    ticker: feed('ticker'), book: feed('book'), candles: feed('candles'),
    arbitrage: ask('arbitrage'), funding: ask('funding'), accounts: ask('accounts'), orders: ask('orders'), strategies: ask('strategies'), metricHistory: ask('metricHistory'),
    col: box('col'), row: box('row'),
    text: (value, p = {}) => node('text', { text: String(value ?? ''), size: p.size, color: p.color, bold: !!p.bold }),
    title: (value) => node('text', { text: String(value ?? ''), bold: true }),
    table: (heads, rows) => node('table', { heads: (heads || []).map(String), rows: (rows || []).slice(0, 300).map((r) => r.map((c) => c && typeof c === 'object' ? { text: String(c.text ?? ''), color: c.color } : { text: String(c ?? '') })) }),
    line: (series, p = {}) => node('line', { height: p.height || 140, series: (Array.isArray(series[0]?.points) ? series : [{ points: series }]).map((s) => ({ color: s.color, points: s.points.filter((x) => Number.isFinite(x[1])) })) }),
    bar: (share, p = {}) => node('bar', { share: Math.max(0, Math.min(1, Number(share) || 0)), color: p.color }),
    button: (label, onPress, p = {}) => { actions.push(onPress); return node('button', { text: String(label), action: actions.length - 1, primary: !!p.primary }); },
    input: (name, p = {}) => { if (values[name] === undefined) values[name] = String(p.value ?? ''); return node('input', { name: String(name), text: values[name], placeholder: String(p.placeholder ?? '') }); },
    value: (name) => values[name] ?? '',
    number: (v, digits = 2) => { const n = Number(v); if (!Number.isFinite(n)) return '…'; const [a, b] = Math.abs(n).toFixed(digits).split('.'); return (n < 0 ? '-' : '') + a.replace(/\B(?=(\d{3})+(?!\d))/g, ',') + (b ? '.' + b : ''); },
    order: (o) => { orders.push(o); },
  };
  Object.defineProperty(desk, 'state', { get: () => state, set: (v) => { state = v; } });
  Object.defineProperty(desk, 'now', { get: () => Date.now() });
  globalThis.__host = Object.freeze({
    ok: () => !!draw,
    render: (s) => {
      const m = parse(s); feeds = m.feeds; answers = m.answers; wants = []; questions = []; actions = []; size = 0;
      const tree = kids([draw(desk)]);
      return text({ tree: node('col', {}, tree), wants, questions });
    },
    act: (s) => { const m = parse(s); Object.assign(values, m.values); orders = []; if (typeof actions[m.action] === 'function') actions[m.action](desk); return text(orders); },
  });
})();
