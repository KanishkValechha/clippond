plugins {
    alias(libs.plugins.android.application) apply false
    alias(libs.plugins.kotlin.compose) apply false
    alias(libs.plugins.kotlin.serialization) apply false
    alias(libs.plugins.roborazzi) apply false
}
buildscript {
    // The Android plugin brings an older Kotlin of its own.
    dependencies { classpath(libs.kotlin.gradle) }
}
