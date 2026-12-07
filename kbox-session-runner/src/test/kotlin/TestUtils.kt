package dev.kbox.session.runner

import dev.kbox.session.runner.compiler.KotlinJsCompilerFacade
import org.junit.jupiter.api.Assumptions
import java.io.File

class TestKotlinDist(val rootDir: File) {
    private val distDir: File = File(rootDir, "dist")

    val libDir: File by lazy {
        when {
            File(distDir, "kotlinc/lib").isDirectory -> File(distDir, "kotlinc/lib")
            File(distDir, "lib").isDirectory -> File(distDir, "lib")
            else -> error("Invalid dist directory: 'lib' folder not found under $distDir. Make sure you built the compiler bundle via ./gradlew dist.")
        }
    }

    val kotlincJarFiles: List<File> by lazy {
        libDir.listFiles { file -> file.isFile && file.extension.equals("jar", ignoreCase = true) }
            ?.sortedBy { it.name }
            ?: emptyList()
    }

    val jsStdlibFile: File by lazy {
        listOf(
            File(libDir, "kotlin-stdlib.klib"),
            File(libDir, "kotlin-stdlib-js.klib"),
            File(distDir, "kotlinc/lib/kotlin-stdlib.klib"),
            File(distDir, "lib/kotlin-stdlib.klib"),
            File(distDir, "kotlinc/lib/kotlin-stdlib-js.klib"),
            File(distDir, "lib/kotlin-stdlib-js.klib")
        ).firstOrNull { it.isFile }
            ?: error("No Kotlin/JS stdlib found under $distDir. Make sure you built the compiler bundle via ./gradlew dist.")
    }
}

private val defaultLocalMonorepoDir = File("/Users/seclerp/Work/kotlin/kotlin-swc-box-tests")

fun assumeLocalKotlinDist(monorepoDir: File = defaultLocalMonorepoDir): TestKotlinDist {
    Assumptions.assumeTrue(
        monorepoDir.isDirectory,
        "Local Kotlin monorepo not found at ${monorepoDir.absolutePath}"
    )
    val hasLibDir = File(monorepoDir, "dist/kotlinc/lib").isDirectory || File(monorepoDir, "dist/lib").isDirectory
    Assumptions.assumeTrue(
        hasLibDir,
        "Local Kotlin dist lib directory not found under ${monorepoDir.absolutePath}"
    )
    val dist = TestKotlinDist(monorepoDir)
    Assumptions.assumeTrue(
        dist.kotlincJarFiles.isNotEmpty(),
        "No compiler JAR files found in ${dist.libDir.absolutePath}"
    )
    return dist
}

fun createLocalSnapshotJsCompiler(jarFiles: List<File>): KotlinJsCompilerFacade {
    return KotlinJsCompilerFacade(jarFiles.map { it.toURI().toURL() }.toTypedArray())
}
