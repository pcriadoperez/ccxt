package ccxt

import (
	"testing"
	"time"
)

func staleWakeClient() *Client {
	return NewClient("ws://stale-wake", nil, nil, nil, nil)
}

func woken(ch <-chan AsyncResult[any]) bool {
	select {
	case <-ch:
		return true
	case <-time.After(30 * time.Millisecond):
		return false
	}
}

func staleWakeRow(symbol string, id string) map[string]any {
	return map[string]any{"symbol": symbol, "outcome": symbol, "side": id, "id": id}
}

// The consumer polls between Append and Resolve, then asks for the next update: the late
// Resolve must not hand it the same rows again, the next append must (ccxt/ccxt#28385).
func TestResolveSkipsRowsAlreadyPolled(t *testing.T) {
	for name, cache := range map[string]WsArrayCache{
		"ArrayCache":               NewArrayCache(10),
		"ArrayCacheBySymbolById":   NewArrayCacheBySymbolById(10),
		"ArrayCacheByOutcomeById":  NewArrayCacheByOutcomeById(10),
		"ArrayCacheBySymbolBySide": NewArrayCacheBySymbolBySide(),
		"ArrayCacheByTimestamp":    NewArrayCacheByTimestamp(10),
	} {
		for _, symbol := range []any{nil, "A"} {
			t.Run(name, func(t *testing.T) {
				cache.(interface{ Clear() }).Clear()
				client := staleWakeClient()
				cache.Append(staleWakeRow("A", "1"))
				cache.GetLimit(symbol, nil)
				next := client.Future("trades")
				client.Resolve(cache, "trades")
				if woken(next) {
					t.Fatal("woken for rows it already polled")
				}
				cache.Append(staleWakeRow("A", "2"))
				client.Resolve(cache, "trades")
				if !woken(next) {
					t.Fatal("not woken for a new row")
				}
			})
		}
	}
}

func TestResolveStillWakesForUnseenRows(t *testing.T) {
	check := func(name string, want func(cache *ArrayCache, client *Client) <-chan AsyncResult[any]) {
		t.Run(name, func(t *testing.T) {
			cache := NewArrayCache(10)
			client := staleWakeClient()
			waiting := want(cache, client)
			client.Resolve(cache, "trades")
			if !woken(waiting) {
				t.Fatal("not woken")
			}
		})
	}
	check("newUpdates off, nobody polls", func(cache *ArrayCache, client *Client) <-chan AsyncResult[any] {
		cache.Append(staleWakeRow("A", "1"))
		return client.Future("trades")
	})
	check("another consumer polled after this one started waiting", func(cache *ArrayCache, client *Client) <-chan AsyncResult[any] {
		waiting := client.Future("trades")
		cache.Append(staleWakeRow("A", "1"))
		cache.GetLimit("A", nil)
		return waiting
	})
	check("only another scope polled the row", func(cache *ArrayCache, client *Client) <-chan AsyncResult[any] {
		cache.GetLimit(nil, nil)
		cache.Append(staleWakeRow("A", "1"))
		cache.GetLimit("A", nil)
		return client.Future("trades")
	})
	check("the cache was cleared", func(cache *ArrayCache, client *Client) <-chan AsyncResult[any] {
		cache.Append(staleWakeRow("A", "1"))
		cache.GetLimit("A", nil)
		cache.Clear()
		return client.Future("trades")
	})
	check("one more row than polled", func(cache *ArrayCache, client *Client) <-chan AsyncResult[any] {
		cache.Append(staleWakeRow("A", "1"))
		cache.GetLimit("A", nil)
		cache.Append(staleWakeRow("A", "2"))
		return client.Future("trades")
	})
}

func TestResolveNilCacheDoesNotPanic(t *testing.T) {
	client := staleWakeClient()
	waiting := client.Future("trades")
	client.Resolve((*ArrayCache)(nil), "trades")
	if !woken(waiting) {
		t.Fatal("not woken")
	}
}
