package dev.kbox.daemon.compiler

import java.io.File

enum class CompilationMode {
    KT_TO_JS_KLIB,
    KLIB_TO_JS
}

fun buildModeArguments(
    mode: CompilationMode,
    inputs: List<File>,
    outputDir: File,
    stdlib: File,
    extraArgs: List<String>
): List<String> = when (mode) {
    CompilationMode.KT_TO_JS_KLIB -> {
        require(inputs.isNotEmpty()) { "KT_TO_JS_KLIB requires at least one input file" }
        inputs.map { it.absolutePath } +
            listOf(
                "-Xir-produce-klib-dir",
                "-libraries", stdlib.absolutePath,
                "-ir-output-dir", outputDir.absolutePath
            ) + extraArgs
    }
    CompilationMode.KLIB_TO_JS -> {
        require(inputs.size == 1) { "KLIB_TO_JS requires exactly one input klib" }
        listOf(
            "-Xir-produce-js",
            "-Xinclude=${inputs.single().absolutePath}",
            "-libraries", stdlib.absolutePath + File.pathSeparator + inputs.single().absolutePath,
            "-ir-output-dir", outputDir.absolutePath
        ) + extraArgs
    }
}
