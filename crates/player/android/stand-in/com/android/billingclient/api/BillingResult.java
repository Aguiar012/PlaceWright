package com.android.billingclient.api;

public final class BillingResult {
    private int code;
    private String message = "";

    static BillingResult of(int code) {
        return newBuilder().setResponseCode(code).setDebugMessage("as the stand-in was told").build();
    }

    public int getResponseCode() {
        return code;
    }

    public String getDebugMessage() {
        return message;
    }

    public static Builder newBuilder() {
        return new Builder();
    }

    public static final class Builder {
        private final BillingResult result = new BillingResult();

        public Builder setResponseCode(int code) {
            result.code = code;
            return this;
        }

        public Builder setDebugMessage(String message) {
            result.message = message;
            return this;
        }

        public BillingResult build() {
            return result;
        }
    }
}
