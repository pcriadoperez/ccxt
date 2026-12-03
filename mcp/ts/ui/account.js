// Shared machinery of the account views (balance.html, orders.html, positions.html): an
// account's own data as a sortable table. Inlined after bridge.js and table.js by the same
// include mechanism (ts/ui.ts); it needs window.ccxtApp and window.ccxtTable.
//
// window.ccxtAccount — three pieces:
//
//   format        helpers that turn untrusted payload values into text: text, number, time,
//                 plural, capital, compact, price, percent, quantity, money. A value that is
//                 not there prints as "–": nothing here ever stands in a number for it
//
//   uniqueKeys () a function (base, index) that makes repeated row keys distinct
//
//   view (spec) -> { data, rows, nodes, setNote, start }
//                 what the three views have in common, built on ccxtTable's loader and grid:
//                 the account / environment heading, the readout under the table, the note
//                 line, search and pages for a long list (as in show_table), and the render
//                 cycle. `spec` supplies what differs: name, list, tool, noun, hint, columns,
//                 search (the row keys a search reads), normalize (entry, index), caption (),
//                 header (), empty (), readout (node, row), fallbackArgs ().
//
// There is no live mode: account data is re-read with Refresh, which calls the view's tool
// again with the arguments of the original call (the account name, never a credential).
(function () {
    'use strict';
    var app = window.ccxtApp;
    var table = window.ccxtTable;

    // ---- format ---------------------------------------------------------------------

    // every field of the payload is optional and none of it is trusted to have its type
    function text (value) {
        if (app.isNumber (value)) {
            return String (value);
        }
        return (typeof value === 'string' && value) ? value : undefined;
    }

    function number (value) {
        // "+ 0" turns a negative zero into zero: it would print as "-0"
        return app.isNumber (value) ? value + 0 : undefined;
    }

    // outside the range a Date can hold, bridge.dateTime would throw
    function time (value) {
        return (app.isNumber (value) && Math.abs (value) <= 8.64e15) ? value : undefined;
    }

    function plural (count, word) {
        return count + ' ' + word + ((count === 1) ? '' : 's');
    }

    function capital (value) {
        return value ? value.charAt (0).toUpperCase () + value.slice (1) : value;
    }

    // bridge.compact, bridge.price and bridge.percent stop at "T": beyond it, and below what
    // fits a table cell, a number is written with its exponent instead of a row of zeros
    function exponent (value) {
        return value.toExponential (2).replace (/-/g, '−').replace ('e+', 'e');
    }

    function extreme (value) {
        var size = Math.abs (value);
        return size >= 1e15 || (size > 0 && size < 1e-8);
    }

    function compact (value) {
        return (app.isNumber (value) && extreme (value)) ? exponent (value) : app.compact (value);
    }

    function price (value) {
        return (app.isNumber (value) && extreme (value)) ? exponent (value) : app.price (value);
    }

    function percent (value) {
        if (app.isNumber (value) && Math.abs (value) >= 1e15) {
            return ((value > 0) ? '+' : '−') + exponent (Math.abs (value)) + '%';
        }
        // a loss too small to print is not "−0.00%"
        return app.percent ((app.isNumber (value) && Math.abs (value) < 0.005) ? 0 : value);
    }

    // An amount of an asset or of contracts: the digits the venue reported, up to ~9
    // significant ones (bridge.price pads to two decimals, which reads as money).
    function quantity (value) {
        if (!app.isNumber (value)) {
            return '–';
        }
        var size = Math.abs (value);
        if (size === 0) {
            return '0';
        }
        if (size >= 1e9 || extreme (value)) {
            return compact (value);
        }
        if (size < 1) {
            return app.number (value, { maximumSignificantDigits: 6 });
        }
        return app.number (value, { maximumFractionDigits: Math.max (0, 8 - Math.floor (Math.log (size) / Math.LN10 + 1e-9)) });
    }

    // a value in the quote or settle currency
    function money (value) {
        if (!app.isNumber (value)) {
            return '–';
        }
        var size = Math.abs (value);
        if (size >= 1e9) {
            return compact (value);
        }
        if (size >= 1 || size === 0) {
            return app.number (value, { minimumFractionDigits: 2, maximumFractionDigits: 2 });
        }
        return price (value);
    }

    // A row key that is not unique hands focus (and the readout) to the first row sharing it
    // when the board is rebuilt, so a repeated key gets its ordinal. Rows are normalized in
    // order, index 0 first: that is where the count starts over.
    function uniqueKeys () {
        var seenKeys = {};
        return function (base, index) {
            if (index === 0) {
                seenKeys = {};
            }
            var count = seenKeys['k' + base] = (seenKeys['k' + base] || 0) + 1;
            return (count === 1) ? base : base + '#' + count;
        };
    }

    // ---- view -----------------------------------------------------------------------

    // the one thing about an account that must never be misread is whether it is real: LIVE
    // is a solid pill, the practice environments an outline — told apart by the word and the
    // form, not by a colour
    var ENVIRONMENTS = {
        live: [ 'LIVE', 'Live account: real funds' ],
        sandbox: [ 'TESTNET', 'Testnet account: practice funds, nothing here is real' ],
        demo: [ 'DEMO', 'Demo trading account: simulated funds' ]
    };

    function setEnvironment (node, value) {
        var known = (typeof value === 'string' && Object.prototype.hasOwnProperty.call (ENVIRONMENTS, value)) ? ENVIRONMENTS[value] : null;
        node.hidden = !known;
        // not the class "live": that one is the live-mode indicator of shared.css
        node.className = 'env' + ((value === 'live') ? ' real' : '');
        node.textContent = known ? known[0] : '';
        node.title = known ? known[1] : '';
    }

    // Long lists get show_table's search box and 25-row pages (table.js's visible / onSort
    // hooks); a short one is shown whole, without them
    var PAGE_SIZE = 25;
    var SEARCH_FROM = 10;

    function view (spec) {
        var readoutHeight = 0;
        var nodes = {};
        [ 'heading', 'venue', 'accountwrap', 'account', 'env', 'hero', 'figure', 'context', 'asof', 'search', 'refresh', 'board', 'pager', 'previous', 'next', 'range', 'readout', 'note', 'status' ].forEach (function (id) {
            nodes[id] = document.getElementById (id);
        });
        var self = { data: null, rows: [], nodes: nodes };
        var grid;
        var source;
        var page = 0;
        var words = [];

        function releaseReadout () {
            readoutHeight = 0;
            nodes.readout.style.minHeight = '';
        }

        self.setNote = function (lines) {
            nodes.note.textContent = lines.join (' · ');
            nodes.note.hidden = !lines.length;
        };

        // a row matches when every word of the query is in the text of its searchable fields
        function matches (row) {
            if (!words.length) {
                return true;
            }
            var shown = (spec.search || []).map (function (key) {
                return (row[key] === undefined) ? '' : String (row[key]);
            }).join (' ').toLowerCase ();
            return words.every (function (word) { return shown.indexOf (word) !== -1; });
        }

        function matching () {
            return self.rows.filter (matches);
        }

        function pageCount () {
            return Math.max (1, Math.ceil (matching ().length / PAGE_SIZE));
        }

        function showPager () {
            var count = matching ().length;
            page = Math.min (page, pageCount () - 1);
            var first = page * PAGE_SIZE;
            nodes.pager.hidden = !self.rows.length || (count <= PAGE_SIZE && count > 0);
            nodes.previous.hidden = nodes.next.hidden = count <= PAGE_SIZE;
            nodes.previous.disabled = page === 0;
            nodes.next.disabled = page >= pageCount () - 1;
            nodes.range.textContent = count ? (first + 1) + '–' + Math.min (first + PAGE_SIZE, count) + ' of ' + count : 'No rows match the search.';
        }

        // the search or the page changed: the same table, drawn again
        function redraw () {
            showPager ();
            nodes.board.scrollTop = 0;
            grid.refresh ();
        }

        function render () {
            var data = self.data;
            if (!data) {
                return;
            }
            var kept = grid.place ();
            var account = text (data.account);
            nodes.venue.textContent = text (data.exchangeName) || text (data.exchange) || '';
            nodes.account.textContent = account || '';
            nodes.account.title = account ? 'Account ' + account : '';
            setEnvironment (nodes.env, data.environment);
            nodes.accountwrap.hidden = !account && nodes.env.hidden;
            spec.header ();
            nodes.refresh.hidden = !app.canCallTools ();
            nodes.refresh.disabled = source.busy;
            nodes.search.hidden = self.rows.length < SEARCH_FROM;
            if (nodes.search.hidden && nodes.search.value) {
                nodes.search.value = '';
                words = [];
            }
            nodes.readout.hidden = !self.rows.length;
            releaseReadout ();
            showPager ();
            nodes.board.textContent = '';
            grid.clear ();
            if (!self.rows.length) {
                nodes.board.className = 'board';
                nodes.board.appendChild (app.element ('div', 'empty', spec.empty ()));
            } else {
                grid.build ();
                grid.restore (kept);
            }
        }

        grid = table.grid ({
            board: nodes.board,
            columns: spec.columns,
            // every row, so a row's index is its position in the payload; the search and the
            // page only decide which of them are drawn
            rows: function () { return self.rows; },
            visible: function (ordered) {
                return ordered.filter (matches).slice (page * PAGE_SIZE, (page + 1) * PAGE_SIZE);
            },
            onSort: function () {
                page = 0;
                showPager ();
            },
            caption: spec.caption,
            onActive: function (index, row) {
                nodes.readout.textContent = '';
                if (row) {
                    spec.readout (nodes.readout, row);
                } else {
                    nodes.readout.appendChild (app.element ('span', '', spec.hint));
                }
                // The readout wraps, and how many lines it takes depends on the row. It only
                // ever grows (until the data or the width changes): a view that shrank again
                // when the pointer left would move the page under that pointer.
                if (nodes.readout.offsetHeight > readoutHeight) {
                    readoutHeight = nodes.readout.offsetHeight;
                    nodes.readout.style.minHeight = readoutHeight + 'px';
                }
            }
        });

        source = table.loader ({
            name: spec.name,
            tool: spec.tool,
            noun: spec.noun,
            nodes: nodes,
            usable: function (payload) {
                return !!payload && payload.view === spec.name && Array.isArray (payload[spec.list]);
            },
            apply: function (payload) {
                self.data = payload;
                self.rows = payload[spec.list].filter (function (entry) { return entry && typeof entry === 'object'; }).map (spec.normalize);
                page = 0;
                source.setStatus ('');
            },
            render: render,
            fallbackArgs: spec.fallbackArgs
        });

        self.start = function () {
            var lastWidth = document.documentElement.clientWidth;
            window.addEventListener ('resize', function () {
                // the height grows with the content: only a new width changes how the readout wraps
                var width = document.documentElement.clientWidth;
                if (width !== lastWidth) {
                    lastWidth = width;
                    releaseReadout ();
                    if (grid.built ()) {
                        grid.setActive (grid.active ());
                    }
                }
            });
            nodes.search.addEventListener ('input', function () {
                words = nodes.search.value.toLowerCase ().split (/\s+/).filter (function (word) { return word; });
                page = 0;
                redraw ();
            });
            nodes.previous.addEventListener ('click', function () {
                page = Math.max (0, page - 1);
                redraw ();
            });
            nodes.next.addEventListener ('click', function () {
                page = Math.min (pageCount () - 1, page + 1);
                redraw ();
            });
            source.start ();
        };

        return self;
    }

    window.ccxtAccount = {
        format: { text: text, number: number, time: time, plural: plural, capital: capital, compact: compact, price: price, percent: percent, quantity: quantity, money: money },
        uniqueKeys: uniqueKeys,
        view: view
    };
}) ();
