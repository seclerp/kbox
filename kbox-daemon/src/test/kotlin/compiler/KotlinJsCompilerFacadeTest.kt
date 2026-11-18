package dev.kbox.daemon.compiler

import dev.kbox.daemon.createLocalSnapshotJsCompiler
import java.io.File
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertNotNull
import kotlin.test.assertTrue

class KotlinJsCompilerFacadeTest {
    @Test
    fun testCompileErrorsCollected() {
        val monorepoDir = File("/Users/seclerp/Work/kotlin/kotlin-swc-box-tests")
        if (!monorepoDir.exists()) return

        val root = KotlinMonorepoRoot(monorepoDir)
        createLocalSnapshotJsCompiler(root).use { compiler ->
            val tempDir = kotlin.io.path.createTempDirectory("kbox-test-errors").toFile()
            try {
                val testFile = File(tempDir, "test.kt")
                testFile.writeText("val x: Int = \"invalid type\"")

                val outDir = File(tempDir, "out")
                outDir.mkdirs()

                val args = buildModeArguments(
                    CompilationMode.KT_TO_JS_KLIB,
                    listOf(testFile),
                    outDir,
                    root.jsStdlibFile,
                    listOf("-ir-output-name", testFile.nameWithoutExtension)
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
        val monorepoDir = File("/Users/seclerp/Work/kotlin/kotlin-swc-box-tests")
        if (!monorepoDir.exists()) return

        val root = KotlinMonorepoRoot(monorepoDir)
        createLocalSnapshotJsCompiler(root).use { compiler ->
            val tempDir = kotlin.io.path.createTempDirectory("kbox-test-success").toFile()
            try {
                val testFile = File(tempDir, "test.kt")
                testFile.writeText("fun test(): String = \"hello\"")

                val outDir = File(tempDir, "out")
                outDir.mkdirs()

                val args = buildModeArguments(
                    CompilationMode.KT_TO_JS_KLIB,
                    listOf(testFile),
                    outDir,
                    root.jsStdlibFile,
                    listOf("-ir-output-name", testFile.nameWithoutExtension)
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
        val monorepoDir = File("/Users/seclerp/Work/kotlin/kotlin-swc-box-tests")
        if (!monorepoDir.exists()) return

        val root = KotlinMonorepoRoot(monorepoDir)
        createLocalSnapshotJsCompiler(root).use { compiler ->
            val tempDir = kotlin.io.path.createTempDirectory("kbox-test-warnings").toFile()
            try {
                val testFile = File(tempDir, "test.kt")
                testFile.writeText("@Deprecated(\"old\")\nfun oldFun() {}\nfun test() {\n    oldFun()\n}")

                val outDir = File(tempDir, "out")
                outDir.mkdirs()

                val args = buildModeArguments(
                    CompilationMode.KT_TO_JS_KLIB,
                    listOf(testFile),
                    outDir,
                    root.jsStdlibFile,
                    listOf("-ir-output-name", testFile.nameWithoutExtension)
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
        val monorepoDir = File("/Users/seclerp/Work/kotlin/kotlin-swc-box-tests")
        if (!monorepoDir.exists()) return

        val root = KotlinMonorepoRoot(monorepoDir)
        createLocalSnapshotJsCompiler(root).use { compiler ->
            val result = compiler.compile(listOf("-non-existent-compiler-argument-12345"))
            assertFalse(result.isSuccess)
            assertTrue(result.hasErrors)
            assertTrue(result.diagnostics.any { it.severity.isError })
        }
    }
}
