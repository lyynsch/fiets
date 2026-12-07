# Add project specific ProGuard rules here.
# You can control the set of applied configuration files using the
# proguardFiles setting in build.gradle.
#
# For more details, see
#   http://developer.android.com/guide/developing/tools/proguard.html

# If your project uses WebView with JS, uncomment the following
# and specify the fully qualified class name to the JavaScript interface
# class:
#-keepclassmembers class fqcn.of.javascript.interface.for.webview {
#   public *;
#}

# Uncomment this to preserve the line number information for
# debugging stack traces.
#-keepattributes SourceFile,LineNumberTable

# If you keep the line number information, uncomment this to
# hide the original source file name.
#-renamesourcefileattribute SourceFile
# btleplug's Android backend and jni-utils: only Rust uses these classes, through JNI, so R8
# would strip or rename them. Rust looks them up by name and calls their methods and fields.
-keep class com.nonpolynomial.btleplug.** { *; }
-keep class io.github.gedgygedgy.rust.** { *; }
# The activity's native method, which starts btleplug.
-keepclasseswithmembernames class * { native <methods>; }
# Android's default rules (proguard-android-optimize.txt) aren't among this build's files, and
# they keep what reflection reads. Without these the release build crashes at start: Jackson,
# which Tauri's PluginManager sets up, asks an enum for its values().
-keepclassmembers enum * {
    public static **[] values();
    public static ** valueOf(java.lang.String);
}
# Jackson reads annotations and generic types, and finds its own classes by reflection.
-keepattributes *Annotation*,Signature,InnerClasses,EnclosingMethod
-keep class com.fasterxml.jackson.** { *; }
-dontwarn com.fasterxml.jackson.**
