# What R8 must not drop or rename: what the library calls by name.
-keep class dev.placewright.player.PlayerActivity { *; }
-keep class dev.placewright.player.Billing { *; }
# The manifest names it.
-keep class dev.placewright.player.LoginService { <init>(); }
-keepclasseswithmembernames class dev.placewright.player.* { native <methods>; }
-keep class com.google.androidgamesdk.** { *; }
-keep class androidx.core.graphics.Insets** { *; }
-keep class androidx.core.view.WindowInsetsCompat** { *; }
# Google Login's picker. Credential Manager makes the class of its provider by the name in the
# manifest. What else its libraries say of themselves that matters here: a parcel is read by
# the field `CREATOR` of its class.
-keep class dev.placewright.player.GoogleLogin {
    public static void ask(...);
    public static void stop();
    public static void forget(...);
    native <methods>;
}
-keep class androidx.credentials.playservices.CredentialProviderPlayServicesImpl {
    <init>(android.content.Context);
}
-keep class androidx.credentials.playservices.CredentialProviderMetadataHolder { <init>(); }
-keep class androidx.credentials.playservices.controllers.identityauth.HiddenActivity { <init>(); }
-keep class androidx.credentials.playservices.controllers.identitycredentials.IdentityCredentialApiHiddenActivity { <init>(); }
-keepclassmembers class * implements android.os.Parcelable {
    public static final *** CREATOR;
}
-keepnames class * implements com.google.android.gms.common.internal.ReflectedParcelable
-keepclassmembers class com.google.android.gms.common.internal.safeparcel.SafeParcelable {
    public static final *** NULL;
}
# What the manifest names for Google Play's billing library.
-keep class com.android.billingclient.api.ProxyBillingActivity { <init>(); }
-keep class com.android.billingclient.api.ProxyBillingActivityV2 { <init>(); }
-keep class com.google.android.datatransport.cct.CctBackendFactory { <init>(); }
-keep class com.google.android.datatransport.runtime.backends.TransportBackendDiscovery { <init>(); }
-keep class com.google.android.datatransport.runtime.scheduling.jobscheduling.AlarmManagerSchedulerBroadcastReceiver { <init>(); }
-keep class com.google.android.datatransport.runtime.scheduling.jobscheduling.JobInfoSchedulerService { <init>(); }
-keepattributes SourceFile,LineNumberTable
# Classes that what is linked names and that are not in the app. R8 fails the build for any
# other, as code that needs it would end the app. First those that only mark other code, then
# what nothing here comes to: a fragment holds the services for an activity that has asked
# them to, which ours has not; Kotlin's coroutines; restored logins; passkeys; and a watch.
-dontwarn androidx.annotation.**
-dontwarn com.google.android.apps.common.proguard.**
-dontwarn com.google.errorprone.annotations.**
-dontwarn javax.annotation.**
-dontwarn org.checkerframework.**
-dontwarn org.jetbrains.annotations.**
-dontwarn org.jspecify.**
-dontwarn androidx.fragment.app.**
-dontwarn kotlinx.coroutines.**
-dontwarn com.google.android.gms.auth.blockstore.restorecredential.**
-dontwarn com.google.android.gms.fido.**
-dontwarn com.google.android.gms.base.R$drawable
# The library for the keyboard writes what is typed to the system's log, passwords too, and
# that for billing may write what it is asked.
-assumenosideeffects class android.util.Log {
    public static int v(...);
    public static int d(...);
    public static int i(...);
}
