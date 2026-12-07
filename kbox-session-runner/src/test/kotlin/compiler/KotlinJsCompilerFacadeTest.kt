package dev.kbox.session.runner.compiler

import dev.kbox.session.runner.assumeLocalKotlinDist
import dev.kbox.session.runner.createLocalSnapshotJsCompiler
import java.io.File
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertNotNull
import kotlin.test.assertTrue

class KotlinJsCompilerFacadeTest {
    @Test
    fun testCompileErrorsCollected() {
        val dist = assumeLocalKotlinDist()

        createLocalSnapshotJsCompiler(dist.kotlincJarFiles).use { compiler ->
            val tempDir = kotlin.io.path.createTempDirectory("kbox-test-errors").toFile()
            try {
                val testFile = File(tempDir, "test.kt")
                testFile.writeText("val x: Int = \"invalid type\"")

                val outDir = File(tempDir, "out")
                outDir.mkdirs()

                val args = listOf(
                    testFile.absolutePath,
                    "-Xir-produce-klib-dir",
                    "-libraries",
                    dist.jsStdlibFile.absolutePath,
                    "-ir-output-dir",
                    outDir.absolutePath,
                    "-ir-output-name",
                    testFile.nameWithoutExtension
                )
                val result = compiler.compile(args)

                assertFalse(result.isSuccess)
                assertTrue(result.hasErrors)
                assertEquals("COMPILATION_ERROR", result.exitCode)
                assertTrue(result.diagnostics.isNotEmpty())

                val errorDiag = result.diagnostics.find { it.severity.isError }
                assertNotNull(errorDiag, "Expected at least one error diagnostic")
                assertTrue(errorDiag.message.contains("Initializer type mismatch") || errorDiag.message.contains("type mismatch"))

                val location = errorDiag.location
                assertNotNull(location, "Expected location for type mismatch error")
                assertEquals(testFile.absolutePath, location.path)
                assertEquals(1, location.line)
                assertEquals(12, location.column)
            } finally {
                tempDir.deleteRecursively()
            }
        }
    }

    @Test
    fun testCompileSuccess() {
        val dist = assumeLocalKotlinDist()

        createLocalSnapshotJsCompiler(dist.kotlincJarFiles).use { compiler ->
            val tempDir = kotlin.io.path.createTempDirectory("kbox-test-success").toFile()
            try {
                val testFile = File(tempDir, "test.kt")
                testFile.writeText("fun test(): String = \"hello\"")

                val outDir = File(tempDir, "out")
                outDir.mkdirs()

                val args = listOf(
                    testFile.absolutePath,
                    "-Xir-produce-klib-dir",
                    "-libraries",
                    dist.jsStdlibFile.absolutePath,
                    "-ir-output-dir",
                    outDir.absolutePath,
                    "-ir-output-name",
                    testFile.nameWithoutExtension
                )
                val result = compiler.compile(args)

                assertTrue(result.isSuccess)
                assertFalse(result.hasErrors)
                assertEquals("OK", result.exitCode)
            } finally {
                tempDir.deleteRecursively()
            }
        }
    }

    @Test
    fun testCompileWarningsCollected() {
        val dist = assumeLocalKotlinDist()

        createLocalSnapshotJsCompiler(dist.kotlincJarFiles).use { compiler ->
            val tempDir = kotlin.io.path.createTempDirectory("kbox-test-warnings").toFile()
            try {
                val testFile = File(tempDir, "test.kt")
                testFile.writeText("@Deprecated(\"old\")\nfun oldFun() {}\nfun test() {\n    oldFun()\n}")

                val outDir = File(tempDir, "out")
                outDir.mkdirs()

                val args = listOf(
                    testFile.absolutePath,
                    "-Xir-produce-klib-dir",
                    "-libraries",
                    dist.jsStdlibFile.absolutePath,
                    "-ir-output-dir",
                    outDir.absolutePath,
                    "-ir-output-name",
                    testFile.nameWithoutExtension
                )
                val result = compiler.compile(args)

                println("Diagnostics for deprecated call: ${result.diagnostics}")
                assertTrue(result.isSuccess)
                val warningDiag = result.diagnostics.find { it.severity.isWarning && it.message.contains("old") }
                assertNotNull(warningDiag, "Expected a warning diagnostic for deprecated call")
                assertTrue(warningDiag.message.contains("deprecated") || warningDiag.message.contains("old"))
                assertNotNull(warningDiag.location)
                assertEquals(4, warningDiag.location.line)
            } finally {
                tempDir.deleteRecursively()
            }
        }
    }

    @Test
    fun testInvalidArgumentsDiagnostics() {
        val dist = assumeLocalKotlinDist()

        createLocalSnapshotJsCompiler(dist.kotlincJarFiles).use { compiler ->
            val result = compiler.compile(listOf("-non-existent-compiler-argument-12345"))
            assertFalse(result.isSuccess)
            assertTrue(result.hasErrors)
            assertTrue(result.diagnostics.any { it.severity.isError })
        }
    }
}
