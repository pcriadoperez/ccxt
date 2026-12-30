package io.github.ccxt.ws;

import java.math.BigDecimal;
import java.util.List;

/**
 * Order book side for exchanges whose rows carry [price, size, count].
 * A level is removed when either the size or the count is zero or missing:
 * bitfinex removes a price level with a count of 0 and a size of 1.
 * Matches CountedOrderBookSide in ts/src/base/ws/OrderBookSide.ts.
 */
public class CountedOrderBookSide extends OrderBookSide {

    public CountedOrderBookSide(List<Object> deltas, Object depth, boolean side) {
        super(deltas, depth, side);
    }

    @Override
    @SuppressWarnings("unchecked")
    void storeArrayUnsafe(Object delta2) {
        List<Object> delta = (List<Object>) delta2;
        BigDecimal price = toBigDecimal(delta.get(0));
        if (price == null) {
            return;
        }
        double size = (delta.get(1) instanceof Number n) ? n.doubleValue() : 0;
        Object count = delta.size() > 2 ? delta.get(2) : null;
        // bitget keeps the raw [price, size] strings here for its checksum, that is not a count
        boolean hasCount = (count instanceof Number n) ? n.doubleValue() != 0 : count != null;
        this.storeLevel(price, hasCount ? size : 0, delta);
    }

    @Override
    public synchronized void store(Object price, Object amount) {
        throw new UnsupportedOperationException("CountedOrderBookSide.store() needs a count, use storeArray([price, size, count]) instead");
    }

    @Override
    public synchronized OrderBookSide copy() {
        if (this instanceof CountedAsks) {
            return new CountedAsks(this.snapshot(), this.depth);
        } else if (this instanceof CountedBids) {
            return new CountedBids(this.snapshot(), this.depth);
        }
        return new CountedOrderBookSide(this.snapshot(), this.depth, this.side);
    }

    public static class CountedAsks extends CountedOrderBookSide {
        public CountedAsks(List<Object> deltas, Object depth) { super(deltas, depth, false); }
    }

    public static class CountedBids extends CountedOrderBookSide {
        public CountedBids(List<Object> deltas, Object depth) { super(deltas, depth, true); }
    }
}
