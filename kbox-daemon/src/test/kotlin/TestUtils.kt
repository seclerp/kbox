package dev.kbox.daemon

import dev.kbox.daemon.compiler.KotlinJsCompilerFacade
import org.jetbrains.kotlin.cli.common.arguments.Argument
import org.jetbrains.kotlin.cli.common.arguments.CommonCompilerArguments
import org.jetbrains.kotlin.cli.common.arguments.CommonToolArguments
import org.jetbrains.kotlin.cli.common.arguments.K2JSCompilerArguments
import org.junit.jupiter.api.Assumptions
import java.io.File
import java.net.URL
import java.nio.file.Files
import java.nio.file.Path
import java.util.jar.JarEntry
import java.util.jar.JarOutputStream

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

val fakeCompilerClasses: List<Class<*>> = listOf(
    Argument::class.java,
    CommonToolArguments::class.java,
    CommonCompilerArguments::class.java,
    K2JSCompilerArguments::class.java
)

/**
 * Packs the fake compiler argument classes (see `FakeCompilerArguments.kt`) into `fake-compiler.jar` under [dir]
 * and returns it together with the `kotlin-stdlib` jar, the same way a real compiler ships its stdlib.
 */
fun fakeCompilerJar(dir: Path, classes: List<Class<*>> = fakeCompilerClasses): List<Path> {
    val jar = dir.resolve("fake-compiler.jar")
    JarOutputStream(Files.newOutputStream(jar)).use { out ->
        for (clazz in classes) {
            val entryName = clazz.name.replace('.', '/') + ".class"
            val bytes = clazz.getResourceAsStream("/$entryName")?.use { it.readBytes() }
                ?: error("Class file not found for ${clazz.name}")
            out.putNextEntry(JarEntry(entryName))
            out.write(bytes)
            out.closeEntry()
        }
    }
    val stdlibJar = Path.of(KotlinVersion::class.java.protectionDomain.codeSource.location.toURI())
    return listOf(jar, stdlibJar)
}

fun List<Path>.toUrls(): Array<URL> = map { it.toUri().toURL() }.toTypedArray()
