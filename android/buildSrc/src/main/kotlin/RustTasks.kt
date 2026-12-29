import javax.inject.Inject
import org.gradle.api.DefaultTask
import org.gradle.api.file.ConfigurableFileCollection
import org.gradle.api.file.DirectoryProperty
import org.gradle.api.provider.Property
import org.gradle.api.tasks.CacheableTask
import org.gradle.api.tasks.Input
import org.gradle.api.tasks.InputFiles
import org.gradle.api.tasks.Internal
import org.gradle.api.tasks.OutputDirectory
import org.gradle.api.tasks.PathSensitive
import org.gradle.api.tasks.PathSensitivity
import org.gradle.api.tasks.TaskAction
import org.gradle.process.ExecOperations

private const val LIBRARY = "libclippond_android.so"
private const val TARGET = "aarch64-linux-android"

abstract class CargoTask : DefaultTask() {
    /** The Cargo workspace. */
    @get:Internal abstract val workspace: DirectoryProperty

    @get:InputFiles
    @get:PathSensitive(PathSensitivity.RELATIVE)
    abstract val sources: ConfigurableFileCollection

    @get:OutputDirectory abstract val output: DirectoryProperty

    @get:Inject abstract val exec: ExecOperations
}

/** Builds the Rust library, always optimised, so that what we test is what we ship. */
@CacheableTask
abstract class BuildRustLibrary : CargoTask() {
    @get:Internal abstract val ndk: DirectoryProperty
    @get:Input abstract val minSdk: Property<Int>

    /** Where a build for tests looks for new versions. Cargo sees it by itself, and Gradle has to be told. */
    @get:Input abstract val testUpdates: Property<String>

    @TaskAction
    fun build() {
        val host = if (System.getProperty("os.name").startsWith("Mac")) "darwin" else "linux"
        val tools = ndk.get().dir("toolchains/llvm/prebuilt/$host-x86_64/bin").asFile
        val clang = tools.resolve("$TARGET${minSdk.get()}-clang").path
        val root = workspace.get().asFile
        val home = System.getProperty("user.home")
        exec.exec {
            workingDir = root
            environment("CC_aarch64_linux_android", clang)
            environment("AR_aarch64_linux_android", tools.resolve("llvm-ar").path)
            environment("CARGO_TARGET_AARCH64_LINUX_ANDROID_LINKER", clang)
            environment(
                "CARGO_TARGET_AARCH64_LINUX_ANDROID_RUSTFLAGS",
                "--remap-path-prefix=$root=. --remap-path-prefix=$home=~",
            )
            // The bindings are made from its symbols. Android's tools strip it later.
            environment("CARGO_PROFILE_RELEASE_STRIP", "none")
            commandLine(
                "cargo", "build", "--locked", "--release", "--lib",
                "-p", "clippond-android", "--target", TARGET,
            )
        }
        val built = root.resolve("target/$TARGET/release/$LIBRARY")
        built.copyTo(output.get().file("arm64-v8a/$LIBRARY").asFile, overwrite = true)
    }
}

/** Writes the Kotlin side of the Rust library. */
@CacheableTask
abstract class GenerateBindings : CargoTask() {
    @TaskAction
    fun generate() {
        exec.exec {
            workingDir = workspace.get().asFile
            commandLine(
                "cargo", "run", "--locked", "-p", "clippond-android",
                "--features", "bindgen", "--bin", "uniffi-bindgen", "--",
                "generate", "--library", sources.single { it.name == LIBRARY }.path,
                "--language", "kotlin", "--no-format", "--out-dir", output.get().asFile.path,
            )
        }
    }
}
