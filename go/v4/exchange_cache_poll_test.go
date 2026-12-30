package ccxt

import (
	"fmt"
	"sync"
	"testing"
)

func pollLastId(t *testing.T, rows []any) string {
	t.Helper()
	if len(rows) != 1 {
		t.Fatalf("one new row expected, got %d: %v", len(rows), rows)
	}
	return rows[0].(map[string]any)["id"].(string)
}

// A row appended after the count was taken belongs to the next poll: it must not
// push the counted row out of this one, nor be delivered twice (ccxt/ccxt#28385).
func TestGetLimitAndRowsIgnoresLaterAppends(t *testing.T) {
	for name, cache := range map[string]WsArrayCache{
		"ArrayCache":               NewArrayCache(10),
		"ArrayCacheBySymbolById":   NewArrayCacheBySymbolById(10),
		"ArrayCacheByOutcomeById":  NewArrayCacheByOutcomeById(10),
		"ArrayCacheBySymbolBySide": NewArrayCacheBySymbolBySide(),
	} {
		t.Run(name, func(t *testing.T) {
			ex := &BaseExchange{}
			row := func(id string) map[string]any {
				return map[string]any{"symbol": "A", "outcome": "A", "side": id, "id": id, "timestamp": int64(1)}
			}
			cache.Append(row("1"))
			count, view := GetLimitAndRows(cache, nil, nil)
			view.Append(row("2")) // the view still writes to the live cache
			if got := pollLastId(t, ex.FilterBySinceLimit(view, nil, count, "timestamp", true)); got != "1" {
				t.Fatalf("first poll delivered row %s, want 1", got)
			}
			count, view = GetLimitAndRows(cache, nil, nil)
			if got := pollLastId(t, ex.FilterBySinceLimit(view, nil, count, "timestamp", true)); got != "2" {
				t.Fatalf("second poll delivered row %s, want 2", got)
			}
		})
	}
}

func TestGetLimitAndRowsByTimestampAndList(t *testing.T) {
	candles := NewArrayCacheByTimestamp(10)
	candles.Append([]any{int64(1), 1.0})
	count, view := GetLimitAndRows[ArrayCacheInterface](candles, "A", nil)
	candles.Append([]any{int64(2), 2.0})
	if rows := view.ToArray(); *count != 1 || len(rows) != 1 {
		t.Fatalf("candles: count %d, rows %v", *count, rows)
	}
	limit := int64(5)
	count, view = GetLimitAndRows(AsArrayCache([]any{1, 2}), "A", &limit)
	if *count != 5 || len(view.ToArray()) != 2 {
		t.Fatalf("list: count %d, rows %v", *count, view.ToArray())
	}
}

// Every row appended by one goroutine reaches a polling goroutine exactly once.
func TestGetLimitAndRowsDeliversEachRowOnce(t *testing.T) {
	const total = 20000
	cache := NewArrayCache(total)
	ex := &BaseExchange{}
	var writer sync.WaitGroup
	writer.Add(1)
	done := make(chan struct{})
	go func() {
		defer writer.Done()
		for i := 0; i < total; i++ {
			cache.Append(map[string]any{"symbol": "A", "id": fmt.Sprint(i), "n": i})
		}
	}()
	go func() { writer.Wait(); close(done) }()
	next := 0
	seen := 0
	for finished := false; !finished; {
		select {
		case <-done:
			finished = true // one last poll picks up the remainder
		default:
		}
		// a count with nothing new since the last poll repeats that poll's rows,
		// so wait for an append the way a watch call waits for its future
		cache.mu.Lock()
		fresh := len(cache.Data) > seen
		cache.mu.Unlock()
		if !fresh {
			continue
		}
		count, view := GetLimitAndRows[WsArrayCache](cache, "A", nil)
		seen = len(view.ToArray())
		for _, row := range ex.FilterBySinceLimit(view, nil, count, "timestamp", true) {
			if n := row.(map[string]any)["n"].(int); n != next {
				t.Fatalf("row %d delivered, want %d", n, next)
			}
			next++
		}
	}
	if next != total {
		t.Fatalf("%d rows delivered, want %d", next, total)
	}
}
