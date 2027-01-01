package dev.placewright.player;

import android.app.Activity;
import android.content.ActivityNotFoundException;
import android.content.Intent;
import android.content.pm.PackageManager;
import android.content.pm.ResolveInfo;
import android.net.Uri;
import android.os.Bundle;
import android.os.IBinder;

/** A provider's page, in the player's own browser. */
final class Pages {
    /**
     * That a browser may show the page over the app, as a tab of its own with a button that
     * closes it. Most do, and the rest open it as any other. The names are those of AndroidX's
     * `CustomTabsIntent`.
     */
    private static final String SESSION = "android.support.customtabs.extra.SESSION";

    private static final String SHARING = "androidx.browser.customtabs.extra.SHARE_STATE";
    private static final int SHARING_OFF = 2;

    private Pages() {}

    /**
     * The browser the player has chosen, or null where there are several and none is. It is asked
     * for by an address that is nobody's, as an app may have a provider's addresses for its own,
     * and no app but the browser is to have the page.
     */
    private static String browser(Activity activity, Intent page) {
        PackageManager packages = activity.getPackageManager();
        Intent any =
                new Intent(Intent.ACTION_VIEW, Uri.parse("http://www.example.com"))
                        .addCategory(Intent.CATEGORY_BROWSABLE);
        ResolveInfo found = packages.resolveActivity(any, PackageManager.MATCH_DEFAULT_ONLY);
        if (found == null) {
            return null;
        }
        // What asks the player which to use is found too, and opens no page itself.
        String name = found.activityInfo.packageName;
        boolean opens = new Intent(page).setPackage(name).resolveActivity(packages) != null;
        return opens ? name : null;
    }

    static boolean open(Activity activity, String address) {
        Intent page =
                new Intent(Intent.ACTION_VIEW, Uri.parse(address))
                        .addCategory(Intent.CATEGORY_BROWSABLE);
        Bundle asks = new Bundle();
        asks.putBinder(SESSION, (IBinder) null);
        asks.putInt(SHARING, SHARING_OFF);
        page.putExtras(asks);
        page.setPackage(browser(activity, page));
        try {
            activity.startActivity(page);
            return true;
        } catch (ActivityNotFoundException error) {
            return false;
        }
    }

    /**
     * What is over the app in its own task goes, and that is before the player again. A system
     * that does not let an app do so by itself leaves it to the link on the page.
     */
    static void comeBack(Activity activity) {
        activity.startActivity(
                new Intent(activity, activity.getClass())
                        .addFlags(Intent.FLAG_ACTIVITY_CLEAR_TOP | Intent.FLAG_ACTIVITY_SINGLE_TOP));
    }
}
