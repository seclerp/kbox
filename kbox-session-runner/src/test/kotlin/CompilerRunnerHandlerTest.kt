package dev.kbox.session.runner

import dev.kbox.session.runner.assumeLocalKotlinDist
import dev.kbox.session.runner.createLocalSnapshotJsCompiler
import java.io.ByteArrayOutputStream
import java.io.PrintStream
import java.nio.file.Files
import kotlin.test.Test
import kotlin.test.assertEquals

class CompilerRunnerHandlerTest {

    @Test
    fun compilesSourceToKlib() {
        val dist = assumeLocalKotlinDist()
        val tempDir = Files.createTempDirectory("kbox-runner-handler").toFile()
        val router = StdoutRouter(fallback = ByteArrayOutputStream())
        val originalOut = System.out
        try {
            val source = tempDir.resolve("main.kt").apply { writeText("fun main() {}") }
            val outDir = tempDir.resolve("out")

            createLocalSnapshotJsCompiler(dist.kotlincJarFiles).use { facade ->
                val result = CompilerRunnerHandler(facade, router).compile(
                    CompileParams(
                        target = WireTarget.Js,
                        args = listOf(
                            source.absolutePath,
                            "-Xir-produce-klib-dir",
                            "-libraries",
                            dist.jsStdlibFile.absolutePath,
                            "-ir-output-dir",
                            outDir.absolutePath,
                            "-ir-output-name",
                            "main"
                        )
                    )
                )
                assertEquals(0, result.exitCode)
            }
            assertEquals(originalOut, System.out)
        } finally {
            tempDir.deleteRecursively()
        }
    }
}
