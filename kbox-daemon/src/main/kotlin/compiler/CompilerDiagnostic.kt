package dev.kbox.daemon.compiler

data class CompilerDiagnostic(
    val severity: DiagnosticSeverity,
    val message: String,
    val location: DiagnosticLocation? = null
)