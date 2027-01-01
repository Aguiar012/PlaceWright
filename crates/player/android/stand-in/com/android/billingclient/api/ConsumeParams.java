package com.android.billingclient.api;

public final class ConsumeParams {
    String token;

    public static Builder newBuilder() {
        return new Builder();
    }

    public static final class Builder {
        private final ConsumeParams params = new ConsumeParams();

        public Builder setPurchaseToken(String token) {
            params.token = token;
            return this;
        }

        public ConsumeParams build() {
            return params;
        }
    }
}
