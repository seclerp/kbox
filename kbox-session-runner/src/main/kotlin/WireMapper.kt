package dev.kbox.session.runner

import dev.kbox.session.runner.compiler.CompilerDiagnostic
import dev.kbox.session.runner.compiler.CompilerTarget
import dev.kbox.session.runner.compiler.DiagnosticLocation
import dev.kbox.session.runner.compiler.DiagnosticSeverity

fun WireTarget.toDomain(): CompilerTarget = when (this) {
    WireTarget.Js -> CompilerTarget.JS
}

fun DiagnosticSeverity.toWire(): WireSeverity = when (this) {
    DiagnosticSeverity.INFO -> WireSeverity.Info
    DiagnosticSeverity.WARNING -> WireSeverity.Warning
    DiagnosticSeverity.STRONG_WARNING -> WireSeverity.StrongWarning
    DiagnosticSeverity.ERROR -> WireSeverity.Error
    DiagnosticSeverity.EXCEPTION -> WireSeverity.Exception
    DiagnosticSeverity.LOGGING -> WireSeverity.Logging
    DiagnosticSeverity.OUTPUT -> WireSeverity.Output
    DiagnosticSeverity.OTHER -> WireSeverity.Other
}

/**
 * The wire `path` is required, so an absent path is sent as an empty string.
 */
fun DiagnosticLocation.toWire(): WireLocation = WireLocation(
    path = path.orEmpty(),
    line = line.coerceAtLeast(0).toUInt(),
    column = column.coerceAtLeast(0).toUInt(),
    lineEnd = lineEnd.coerceAtLeast(0).toUInt(),
    columnEnd = columnEnd.coerceAtLeast(0).toUInt(),
    lineContent = lineContent
)

fun CompilerDiagnostic.toWire(): WireDiagnostic = WireDiagnostic(
    severity = severity.toWire(),
    message = message,
    location = location?.toWire()
)
