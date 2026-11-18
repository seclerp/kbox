package dev.kbox.daemon.compiler

import java.io.File

class KotlinMonorepoRoot(kotlinSources: File) {
    val distFolder = File(kotlinSources, "dist")

    val libFolder get() = when {
        File(distFolder, "kotlinc/lib").isDirectory -> File(distFolder, "kotlinc/lib")
        File(distFolder, "lib").isDirectory -> File(distFolder, "lib")
        else -> error("Invalid dist directory: 'lib' folder not found under $distFolder. Make sure you built the compiler bundle via ./gradlew dist.")
    }

    val jsStdlibFile get() = File(distFolder, "kotlinc/lib/kotlin-stdlib.klib").takeIf { it.exists() }
        ?: File(distFolder, "lib/kotlin-stdlib.klib").takeIf { it.exists() }
        ?: File(distFolder, "kotlinc/lib/kotlin-stdlib-js.klib").takeIf { it.exists() }
        ?: error("No Kotlin/JS stdlib found. Make sure you built the compiler bundle via ./gradlew dist.")

    val kotlincJarFiles get() = libFolder.listFiles { file -> file.extension.lowercase() == "jar" }
        ?.map { it.toURI().toURL() }
        ?.toTypedArray()
        ?: error("No JAR files found in $libFolder. Make sure you built the compiler bundle via ./gradlew dist.")
}