package com.android.billingclient.api;

import java.util.List;

public final class QueryProductDetailsResult {
    private final List<ProductDetails> found;

    QueryProductDetailsResult(List<ProductDetails> found) {
        this.found = found;
    }

    public List<ProductDetails> getProductDetailsList() {
        return found;
    }
}
