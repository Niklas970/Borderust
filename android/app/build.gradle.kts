plugins {
    alias(libs.plugins.android)
    alias(libs.plugins.compose)
}

val root: File = rootDir.parentFile

/** The app always has the version of the whole program. */
val cargo = Regex("""(?m)^version = "(\d+)\.(\d+)\.(\d+)"""")
    .find(File(root, "Cargo.toml").readText())!!
val label = providers.environmentVariable("BORDERUST_BUILD_NAME").orNull
    ?: cargo.value.substringAfter('"').trimEnd('"')

/** A fourth part counts the test builds since a release. */
val buildCode = (label.split('.').map(String::toInt) + 0).take(4)
    .zip(listOf(10_000_000, 100_000, 1_000, 1)) { part, weight -> part * weight }
    .sum()

val keystore = providers.environmentVariable("ANDROID_KEYSTORE_FILE").orNull

android {
    namespace = "io.github.niklas970.borderust"
    compileSdk { version = release(37) { minorApiLevel = 1 } }
    ndkVersion = "28.2.13676358"

    defaultConfig {
        applicationId = "io.github.niklas970.borderust"
        // Since then, every app may put files into the Downloads folder.
        minSdk = 29
        targetSdk = 36
        versionCode = buildCode
        versionName = label
    }

    signingConfigs {
        if (keystore != null) {
            create("release") {
                storeFile = file(keystore)
                storePassword = System.getenv("ANDROID_KEYSTORE_PASSWORD")
                keyAlias = "borderust"
                keyPassword = System.getenv("ANDROID_KEYSTORE_PASSWORD")
            }
        }
    }

    buildTypes {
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
    androidResources { generateLocaleConfig = true }
    testOptions { unitTests.isIncludeAndroidResources = true }
    lint {
        warningsAsErrors = true
        disable += listOf("GradleDependency", "NewerVersionAvailable", "AndroidGradlePluginVersion", "OldTargetApi", "ObsoleteSdkInt")
    }
}

dependencies {
    implementation(platform(libs.compose.bom))
    implementation(libs.activity)
    implementation(libs.core)
    implementation(libs.compose.material)
    testImplementation(libs.junit)
    testImplementation(libs.robolectric)
    testImplementation(platform(libs.compose.bom))
    testImplementation(libs.compose.test)
    debugImplementation(libs.compose.test.manifest)
}

/** Builds the part in Rust for every kind of phone. */
abstract class CargoNdk : DefaultTask() {
    @get:javax.inject.Inject
    abstract val exec: org.gradle.process.ExecOperations

    @get:Input
    abstract val targets: ListProperty<String>

    @get:Input
    abstract val buildName: Property<String>

    @get:Internal
    abstract val workspace: DirectoryProperty

    @get:Internal
    abstract val ndk: DirectoryProperty

    @get:OutputDirectory
    abstract val output: DirectoryProperty

    @TaskAction
    fun build() {
        val targets = targets.get().flatMap { listOf("--target", it) }
        exec.exec {
            workingDir(workspace)
            environment("ANDROID_NDK_HOME", ndk.get().asFile.path)
            environment("BORDERUST_BUILD_NAME", buildName.get())
            commandLine(
                listOf("cargo", "ndk", "--platform", "29") + targets +
                    listOf("--output-dir", output.get().asFile.path) +
                    listOf("build", "--locked", "--release", "--package", "borderust-mobile"),
            )
        }
    }
}

androidComponents {
    onVariants { variant ->
        val name = variant.name.replaceFirstChar(Char::uppercase)
        val native = tasks.register<CargoNdk>("cargo$name") {
            targets = providers.gradleProperty("targets").orElse("arm64-v8a,armeabi-v7a,x86_64")
                .map { it.split(',') }
            buildName = label
            workspace = root
            ndk = sdkComponents.ndkDirectory
            // Cargo knows better what has changed.
            outputs.upToDateWhen { false }
        }
        variant.sources.jniLibs?.addGeneratedSourceDirectory(native, CargoNdk::output)
    }
}

/** The tests run on this computer, so they need its own library. */
val hostLibrary = tasks.register<Exec>("cargoHost") {
    workingDir(root)
    commandLine("cargo", "build", "--locked", "--package", "borderust-mobile")
}

tasks.withType<Test>().configureEach {
    dependsOn(hostLibrary)
    systemProperty("java.library.path", File(root, "target/debug").path)
}
