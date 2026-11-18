package dev.kbox.daemon.grpc

import dev.kbox.daemon.compiler.CompilerDiagnostic
import dev.kbox.daemon.compiler.DiagnosticLocation
import dev.kbox.daemon.compiler.DiagnosticSeverity
import dev.kbox.daemon.proto.compilerDiagnostic
import dev.kbox.daemon.proto.diagnosticLocation

fun DiagnosticSeverity.toProto(): dev.kbox.daemon.proto.DiagnosticSeverity = when (this) {
    DiagnosticSeverity.INFO -> dev.kbox.daemon.proto.DiagnosticSeverity.DIAGNOSTIC_SEVERITY_INFO
    DiagnosticSeverity.WARNING -> dev.kbox.daemon.proto.DiagnosticSeverity.DIAGNOSTIC_SEVERITY_WARNING
    DiagnosticSeverity.STRONG_WARNING -> dev.kbox.daemon.proto.DiagnosticSeverity.DIAGNOSTIC_SEVERITY_STRONG_WARNING
    DiagnosticSeverity.ERROR -> dev.kbox.daemon.proto.DiagnosticSeverity.DIAGNOSTIC_SEVERITY_ERROR
    DiagnosticSeverity.EXCEPTION -> dev.kbox.daemon.proto.DiagnosticSeverity.DIAGNOSTIC_SEVERITY_EXCEPTION
    DiagnosticSeverity.LOGGING -> dev.kbox.daemon.proto.DiagnosticSeverity.DIAGNOSTIC_SEVERITY_LOGGING
    DiagnosticSeverity.OUTPUT -> dev.kbox.daemon.proto.DiagnosticSeverity.DIAGNOSTIC_SEVERITY_OUTPUT
    DiagnosticSeverity.OTHER -> dev.kbox.daemon.proto.DiagnosticSeverity.DIAGNOSTIC_SEVERITY_OTHER
}

fun DiagnosticLocation.toProto(): dev.kbox.daemon.proto.DiagnosticLocation =
    diagnosticLocation {
        this@toProto.path?.let { path = it }
        line = this@toProto.line
        column = this@toProto.column
        lineEnd = this@toProto.lineEnd
        columnEnd = this@toProto.columnEnd
        this@toProto.lineContent?.let { lineContent = it }
    }

fun CompilerDiagnostic.toProto(): dev.kbox.daemon.proto.CompilerDiagnostic =
    compilerDiagnostic {
        severity = this@toProto.severity.toProto()
        message = this@toProto.message
        this@toProto.location?.let { location = it.toProto() }
    }
