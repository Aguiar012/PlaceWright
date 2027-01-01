package com.android.billingclient.api;

import java.util.Collections;
import java.util.List;

public final class ProductDetails {
    private final String id;

    ProductDetails(String id) {
        this.id = id;
    }

    public String getProductId() {
        return id;
    }

    public OneTimePurchaseOfferDetails getOneTimePurchaseOfferDetails() {
        return new OneTimePurchaseOfferDetails();
    }

    public List<OneTimePurchaseOfferDetails> getOneTimePurchaseOfferDetailsList() {
        return Collections.singletonList(new OneTimePurchaseOfferDetails());
    }

    public static final class OneTimePurchaseOfferDetails {
        public String getFormattedPrice() {
            return "Nothing (stand-in)";
        }

        public long getPriceAmountMicros() {
            return 0;
        }

        public String getOfferToken() {
            return "offer";
        }

        public Object getRentalDetails() {
            return null;
        }

        public Object getPreorderDetails() {
            return null;
        }
    }
}
