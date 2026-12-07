package dev.kbox.session.runner

import dev.kbox.session.runner.compiler.CompilerDiagnostic
import dev.kbox.session.runner.compiler.CompilerTarget
import dev.kbox.session.runner.compiler.DiagnosticLocation
import dev.kbox.session.runner.compiler.DiagnosticSeverity

fun CompilerTarget.toWire(): WireTarget = when (this) {
    CompilerTarget.JS -> WireTarget.Js
}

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

fun WireSeverity.toDomain(): DiagnosticSeverity = when (this) {
    WireSeverity.Info -> DiagnosticSeverity.INFO
    WireSeverity.Warning -> DiagnosticSeverity.WARNING
    WireSeverity.StrongWarning -> DiagnosticSeverity.STRONG_WARNING
    WireSeverity.Error -> DiagnosticSeverity.ERROR
    WireSeverity.Exception -> DiagnosticSeverity.EXCEPTION
    WireSeverity.Logging -> DiagnosticSeverity.LOGGING
    WireSeverity.Output -> DiagnosticSeverity.OUTPUT
    WireSeverity.Other -> DiagnosticSeverity.OTHER
}

/**
 * The wire `path` is required, so an absent path is sent as an empty string and read back as `null`.
 */
fun DiagnosticLocation.toWire(): WireLocation = WireLocation(
    path = path.orEmpty(),
    line = line.coerceAtLeast(0).toUInt(),
    column = column.coerceAtLeast(0).toUInt(),
    lineEnd = lineEnd.coerceAtLeast(0).toUInt(),
    columnEnd = columnEnd.coerceAtLeast(0).toUInt(),
    lineContent = lineContent
)

fun WireLocation.toDomain(): DiagnosticLocation = DiagnosticLocation(
    path = path.ifEmpty { null },
    line = line.toInt(),
    column = column.toInt(),
    lineEnd = lineEnd.toInt(),
    columnEnd = columnEnd.toInt(),
    lineContent = lineContent
)

fun CompilerDiagnostic.toWire(): WireDiagnostic = WireDiagnostic(
    severity = severity.toWire(),
    message = message,
    location = location?.toWire()
)

fun WireDiagnostic.toDomain(): CompilerDiagnostic = CompilerDiagnostic(
    severity = severity.toDomain(),
    message = message,
    location = location?.toDomain()
)
