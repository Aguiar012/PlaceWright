package com.android.billingclient.api;

public final class AccountIdentifiers {
    private final String order;

    AccountIdentifiers(String order) {
        this.order = order;
    }

    public String getObfuscatedProfileId() {
        return order;
    }
}
