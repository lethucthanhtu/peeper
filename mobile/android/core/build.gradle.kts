// Pure Kotlin/JVM module: UI models and logic with no Android SDK, UniFFI or Compose
// dependency, so `:core:test` runs before the Rust crate generates any bindings.
plugins {
    alias(libs.plugins.kotlin.jvm)
}

java {
    sourceCompatibility = JavaVersion.VERSION_17
    targetCompatibility = JavaVersion.VERSION_17
}

kotlin {
    jvmToolchain(17)
}

dependencies {
    testImplementation(libs.junit)
}