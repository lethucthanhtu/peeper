# UniFFI bindings talk to the native library through JNA, which looks classes and fields up by
# name at runtime.
-keep class com.sun.jna.** { *; }
-keepclassmembers class * extends com.sun.jna.** { public *; }
-keep class uniffi.** { *; }
-dontwarn java.awt.*
