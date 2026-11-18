package dev.kbox.daemon.compiler

import dev.kbox.daemon.grpc.toModeOrNull
import dev.kbox.daemon.proto.Compiler
import java.io.File
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFailsWith
import kotlin.test.assertNull

class CompilationModeTest {

    @Test
    fun testBuildModeArgumentsKtToJsKlib() {
        val input1 = File("/workspace/src/main.kt")
        val input2 = File("/workspace/src/other.kt")
        val outputDir = File("/workspace/build/klib")
        val stdlib = File("/dist/kotlinc/lib/kotlin-stdlib.klib")
        val extraArgs = listOf("-ir-output-name", "main")

        val args = buildModeArguments(
            mode = CompilationMode.KT_TO_JS_KLIB,
            inputs = listOf(input1, input2),
            outputDir = outputDir,
            stdlib = stdlib,
            extraArgs = extraArgs
        )

        val expected = listOf(
            input1.absolutePath,
            input2.absolutePath,
            "-Xir-produce-klib-dir",
            "-libraries",
            stdlib.absolutePath,
            "-ir-output-dir",
            outputDir.absolutePath,
            "-ir-output-name",
            "main"
        )
        assertEquals(expected, args)
    }

    @Test
    fun testBuildModeArgumentsKlibToJs() {
        val inputKlib = File("/workspace/build/klib")
        val outputDir = File("/workspace/build/js")
        val stdlib = File("/dist/kotlinc/lib/kotlin-stdlib.klib")
        val extraArgs = listOf("-ir-output-name", "main")

        val args = buildModeArguments(
            mode = CompilationMode.KLIB_TO_JS,
            inputs = listOf(inputKlib),
            outputDir = outputDir,
            stdlib = stdlib,
            extraArgs = extraArgs
        )

        val expected = listOf(
            "-Xir-produce-js",
            "-Xinclude=${inputKlib.absolutePath}",
            "-libraries",
            stdlib.absolutePath + File.pathSeparator + inputKlib.absolutePath,
            "-ir-output-dir",
            outputDir.absolutePath,
            "-ir-output-name",
            "main"
        )
        assertEquals(expected, args)
    }

    @Test
    fun testBuildModeArgumentsKlibToJsThrowsOnMultipleInputs() {
        val input1 = File("/workspace/build/klib1")
        val input2 = File("/workspace/build/klib2")
        val outputDir = File("/workspace/build/js")
        val stdlib = File("/dist/kotlinc/lib/kotlin-stdlib.klib")

        assertFailsWith<IllegalArgumentException> {
            buildModeArguments(
                mode = CompilationMode.KLIB_TO_JS,
                inputs = listOf(input1, input2),
                outputDir = outputDir,
                stdlib = stdlib,
                extraArgs = emptyList()
            )
        }
    }

    @Test
    fun testBuildModeArgumentsKtToJsKlibThrowsOnEmptyInputs() {
        val outputDir = File("/workspace/build/klib")
        val stdlib = File("/dist/kotlinc/lib/kotlin-stdlib.klib")

        assertFailsWith<IllegalArgumentException> {
            buildModeArguments(
                mode = CompilationMode.KT_TO_JS_KLIB,
                inputs = emptyList(),
                outputDir = outputDir,
                stdlib = stdlib,
                extraArgs = emptyList()
            )
        }
    }

    @Test
    fun testToModeOrNullMapping() {
        assertEquals(CompilationMode.KT_TO_JS_KLIB, Compiler.KT_TO_JS_KLIB.toModeOrNull())
        assertEquals(CompilationMode.KLIB_TO_JS, Compiler.KLIB_TO_JS.toModeOrNull())
        assertNull(Compiler.COMPILER_UNSPECIFIED.toModeOrNull())
    }
}
