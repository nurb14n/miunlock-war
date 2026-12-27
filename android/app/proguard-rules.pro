# Aturan R8 untuk build release.
# Compose, Material3, dan kotlinx-coroutines membawa consumer rules sendiri.

# OkHttp memakai implementasi TLS opsional yang tidak ada di APK ini.
-dontwarn okhttp3.internal.platform.**
-dontwarn org.conscrypt.**
-dontwarn org.bouncycastle.**
-dontwarn org.openjsse.**

# Pertahankan nama untuk stack trace yang bisa dibaca di log server.
-keepattributes SourceFile,LineNumberTable
-renamesourcefileattribute SourceFile
