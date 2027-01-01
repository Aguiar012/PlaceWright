# What R8 must not drop or rename: what the library calls by name.
-keep class dev.placewright.player.PlayerActivity { *; }
-keep class com.google.androidgamesdk.** { *; }
-keep class androidx.core.graphics.Insets** { *; }
-keep class androidx.core.view.WindowInsetsCompat** { *; }
-keepattributes SourceFile,LineNumberTable
# Named by what is linked and used by nothing that is kept.
-dontwarn androidx.**
-dontwarn kotlin.**
-dontwarn org.jspecify.**
-dontwarn com.google.**
# The library for the keyboard writes what is typed to the system's log, passwords too.
-assumenosideeffects class android.util.Log {
    public static int v(...);
    public static int d(...);
    public static int i(...);
}
