package com.android.billingclient.api;

import java.util.List;

public final class BillingFlowParams {
    String product;
    String account;
    String order;

    public static Builder newBuilder() {
        return new Builder();
    }

    public static final class Builder {
        private final BillingFlowParams params = new BillingFlowParams();

        public Builder setProductDetailsParamsList(List<ProductDetailsParams> products) {
            params.product = products.get(0).product;
            return this;
        }

        public Builder setObfuscatedAccountId(String account) {
            params.account = account;
            return this;
        }

        public Builder setObfuscatedProfileId(String order) {
            params.order = order;
            return this;
        }

        public BillingFlowParams build() {
            return params;
        }
    }

    public static final class ProductDetailsParams {
        String product;

        public static Builder newBuilder() {
            return new Builder();
        }

        public static final class Builder {
            private final ProductDetailsParams params = new ProductDetailsParams();

            public Builder setProductDetails(ProductDetails details) {
                params.product = details.getProductId();
                return this;
            }

            public Builder setOfferToken(String token) {
                return this;
            }

            public ProductDetailsParams build() {
                return params;
            }
        }
    }
}
