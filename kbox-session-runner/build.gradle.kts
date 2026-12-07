plugins {
    kotlin("jvm") version "2.4.20"
    kotlin("plugin.serialization") version "2.4.20"
    application
}

group = "dev.kbox"
version = "0.1.0-SNAPSHOT"

repositories {
    mavenCentral()
}

val serializationVersion = "1.13.0"

dependencies {
    implementation("org.jetbrains.kotlinx:kotlinx-serialization-json:$serializationVersion")
    implementation("com.github.ajalt.clikt:clikt:4.4.0")
    testImplementation(kotlin("test"))
}

kotlin {
    jvmToolchain(21)
}

application {
    mainClass = "dev.kbox.session.runner.MainKt"
    // Required to get rid of JNA / native access warnings on modern JVMs
    // See:
    // - JEP 454: Foreign Function & Memory API
    // - JEP 472: Prepare to Restrict the Use of JNI
    applicationDefaultJvmArgs = listOf(
        "--enable-native-access=ALL-UNNAMED",
        // stdout is the protocol channel: keep the JVM's own output on stderr
        "-Xlog:disable",
        "-Xlog:all=warning:stderr",
        "-XX:+DisplayVMOutputToStderr",
    )
}

tasks.test {
    useJUnitPlatform()
}
