import java.util.Properties

plugins {
    alias(libs.plugins.android.application)
    alias(libs.plugins.kotlin.compose)
    alias(libs.plugins.kotlin.serialization)
    alias(libs.plugins.roborazzi)
}

val minimum = 33

android {
    namespace = "app.clippond"
    compileSdk { version = release(37) { minorApiLevel = 2 } }
    buildToolsVersion = "37.0.0"
    ndkVersion = "29.0.14206865"

    defaultConfig {
        applicationId = "app.clippond"
        minSdk = minimum
        // From 37 on, using the local network needs one more permission.
        targetSdk = 36
        versionCode = 3
        versionName = "0.1.2"
        // For the tests of updates: the same app as a newer version.
        providers.gradleProperty("testVersion").orNull?.let {
            versionCode = 1000
            versionName = it
        }
        ndk { abiFilters += "arm64-v8a" }
    }

    // Kept outside the repository. Without it, a release build comes out unsigned.
    val signing = file("${System.getProperty("user.home")}/.config/clippond/android-signing.properties")
    if (signing.exists()) {
        val p = Properties().apply { signing.inputStream().use(::load) }
        signingConfigs.create("release") {
            storeFile = file(p.getProperty("storeFile"))
            storePassword = p.getProperty("storePassword")
            keyAlias = p.getProperty("keyAlias")
            keyPassword = p.getProperty("storePassword")
        }
    }

    buildTypes {
        debug { applicationIdSuffix = ".debug" }
        release {
            isMinifyEnabled = true
            isShrinkResources = true
            proguardFiles(getDefaultProguardFile("proguard-android-optimize.txt"), "proguard-rules.pro")
            signingConfig = signingConfigs.findByName("release")
        }
    }
    buildFeatures {
        compose = true
        buildConfig = true
    }
    // The word lists are read where they are.
    androidResources { noCompress += "bin" }
    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_21
        targetCompatibility = JavaVersion.VERSION_21
    }
    testOptions.unitTests.isIncludeAndroidResources = true
    lint {
        warningsAsErrors = true
        // See targetSdk, and this is for phones.
        disable += setOf("OldTargetApi", "ChromeOsAbiSupport")
    }
}

val repository = rootDir.parentFile

val buildRustLibrary = tasks.register<BuildRustLibrary>("buildRustLibrary") {
    workspace = repository
    sources.from(
        fileTree(repository.resolve("crates")) { exclude("clippond-desktop", "clippond") },
        repository.resolve("Cargo.toml"),
        repository.resolve("Cargo.lock"),
    )
    ndk = androidComponents.sdkComponents.ndkDirectory
    minSdk = minimum
    testUpdates = providers.environmentVariable("CLIPPOND_TEST_UPDATES").orElse("")
}
val generateBindings = tasks.register<GenerateBindings>("generateBindings") {
    workspace = repository
    sources.from(
        buildRustLibrary.map { it.output.file("arm64-v8a/libclippond_android.so") },
        repository.resolve("crates/clippond-android/uniffi.toml"),
    )
}

androidComponents.onVariants { variant ->
    variant.sources.jniLibs?.addGeneratedSourceDirectory(buildRustLibrary, BuildRustLibrary::output)
    variant.sources.kotlin?.addGeneratedSourceDirectory(generateBindings, GenerateBindings::output)
}

dependencies {
    implementation(platform(libs.compose.bom))
    implementation(libs.compose.ui)
    implementation(libs.compose.material3)
    implementation(libs.compose.tooling.preview)
    implementation(libs.activity.compose)
    implementation(libs.core.ktx)
    implementation(libs.lifecycle.compose)
    implementation(libs.lifecycle.service)
    implementation(libs.navigation.runtime)
    implementation(libs.navigation.ui)
    implementation(libs.camera.camera2)
    implementation(libs.camera.lifecycle)
    implementation(libs.camera.compose)
    implementation(libs.coroutines.android)
    implementation(libs.serialization.core)
    implementation(libs.serialization.json)
    implementation(libs.zxing)
    implementation(libs.autofill)
    implementation(libs.customview)
    implementation(variantOf(libs.jna) { artifactType("aar") })
    debugImplementation(libs.compose.tooling)
    debugImplementation(libs.compose.test.manifest)

    testImplementation(platform(libs.compose.bom))
    testImplementation(libs.junit)
    testImplementation(libs.robolectric)
    testImplementation(libs.compose.test)
    testImplementation(libs.coroutines.test)
    testImplementation(libs.roborazzi.core)
    testImplementation(libs.roborazzi.compose)
    testImplementation(libs.roborazzi.junit)
}
