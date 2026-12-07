package dev.kbox.session.runner.compiler

enum class DiagnosticSeverity {
    INFO,
    WARNING,
    STRONG_WARNING,
    ERROR,
    EXCEPTION,
    LOGGING,
    OUTPUT,
    OTHER;

    val isError: Boolean get() = this == ERROR || this == EXCEPTION
    val isWarning: Boolean get() = this == WARNING || this == STRONG_WARNING

    companion object {
        fun fromSeverityName(name: String): DiagnosticSeverity =
            entries.find { it.name.equals(name, ignoreCase = true) } ?: OTHER
    }
}