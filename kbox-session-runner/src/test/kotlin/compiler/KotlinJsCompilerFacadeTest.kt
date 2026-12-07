package dev.kbox.session.runner.compiler

import dev.kbox.session.runner.assumeLocalKotlinDist
import dev.kbox.session.runner.createLocalSnapshotJsCompiler
import java.io.File
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertNotEquals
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

                assertEquals(COMPILATION_ERROR, result.exitCode)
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

                assertEquals(OK, result.exitCode)
                assertFalse(result.diagnostics.any { it.severity.isError })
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
                assertEquals(OK, result.exitCode)
                val warningDiag = result.diagnostics.find { it.severity in WARNINGS && it.message.contains("old") }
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
            assertNotEquals(OK, result.exitCode)
            assertTrue(result.diagnostics.any { it.severity.isError })
        }
    }

    private companion object {
        /** `ExitCode.OK.code` in the Kotlin compiler. */
        const val OK = 0

        /** `ExitCode.COMPILATION_ERROR.code` in the Kotlin compiler. */
        const val COMPILATION_ERROR = 1

        val WARNINGS = setOf(DiagnosticSeverity.WARNING, DiagnosticSeverity.STRONG_WARNING)
    }
}
