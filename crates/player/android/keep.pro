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
