package dev.kbox.session.runner.compiler

data class DiagnosticLocation(
    val path: String?,
    val line: Int,
    val column: Int,
    val lineEnd: Int = line,
    val columnEnd: Int = column,
    val lineContent: String? = null
)