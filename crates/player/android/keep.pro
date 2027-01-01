# What R8 must not drop or rename: what the library calls by name.
-keep class dev.placewright.player.PlayerActivity { *; }
-keep class dev.placewright.player.Billing { *; }
-keep class com.google.androidgamesdk.** { *; }
-keep class androidx.core.graphics.Insets** { *; }
-keep class androidx.core.view.WindowInsetsCompat** { *; }
# What the manifest names for Google Play's billing library.
-keep class com.android.billingclient.api.ProxyBillingActivity { <init>(); }
-keep class com.android.billingclient.api.ProxyBillingActivityV2 { <init>(); }
-keep class com.google.android.datatransport.cct.CctBackendFactory { <init>(); }
-keep class com.google.android.datatransport.runtime.backends.TransportBackendDiscovery { <init>(); }
-keep class com.google.android.datatransport.runtime.scheduling.jobscheduling.AlarmManagerSchedulerBroadcastReceiver { <init>(); }
-keep class com.google.android.datatransport.runtime.scheduling.jobscheduling.JobInfoSchedulerService { <init>(); }
-keepattributes SourceFile,LineNumberTable
# Named by what is linked and used by nothing that is kept. Any other class that is missing
# fails the build, as it would end the app where it is reached.
-dontwarn kotlinx.coroutines.**
-dontwarn org.jetbrains.annotations.**
-dontwarn org.jspecify.annotations.**
# The library for the keyboard writes what is typed to the system's log, passwords too, and
# that for billing may write what it is asked.
-assumenosideeffects class android.util.Log {
    public static int v(...);
    public static int d(...);
    public static int i(...);
}
