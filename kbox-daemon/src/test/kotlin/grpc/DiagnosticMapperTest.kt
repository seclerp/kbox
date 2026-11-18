package dev.kbox.daemon.grpc

import dev.kbox.daemon.compiler.CompilerDiagnostic
import dev.kbox.daemon.compiler.DiagnosticLocation
import dev.kbox.daemon.compiler.DiagnosticSeverity
import dev.kbox.daemon.proto.DiagnosticSeverity as ProtoSeverity
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertNotNull

class DiagnosticMapperTest {

    @Test
    fun testSeverityMapping() {
        assertEquals(ProtoSeverity.DIAGNOSTIC_SEVERITY_INFO, DiagnosticSeverity.INFO.toProto())
        assertEquals(ProtoSeverity.DIAGNOSTIC_SEVERITY_WARNING, DiagnosticSeverity.WARNING.toProto())
        assertEquals(ProtoSeverity.DIAGNOSTIC_SEVERITY_STRONG_WARNING, DiagnosticSeverity.STRONG_WARNING.toProto())
        assertEquals(ProtoSeverity.DIAGNOSTIC_SEVERITY_ERROR, DiagnosticSeverity.ERROR.toProto())
        assertEquals(ProtoSeverity.DIAGNOSTIC_SEVERITY_EXCEPTION, DiagnosticSeverity.EXCEPTION.toProto())
        assertEquals(ProtoSeverity.DIAGNOSTIC_SEVERITY_LOGGING, DiagnosticSeverity.LOGGING.toProto())
        assertEquals(ProtoSeverity.DIAGNOSTIC_SEVERITY_OUTPUT, DiagnosticSeverity.OUTPUT.toProto())
        assertEquals(ProtoSeverity.DIAGNOSTIC_SEVERITY_OTHER, DiagnosticSeverity.OTHER.toProto())
    }

    @Test
    fun testLocationMapping() {
        val location = DiagnosticLocation(
            path = "/path/to/File.kt",
            line = 42,
            column = 10,
            lineEnd = 42,
            columnEnd = 25,
            lineContent = "val x = 123"
        )
        val protoLoc = location.toProto()
        assertEquals("/path/to/File.kt", protoLoc.path)
        assertEquals(42, protoLoc.line)
        assertEquals(10, protoLoc.column)
        assertEquals(42, protoLoc.lineEnd)
        assertEquals(25, protoLoc.columnEnd)
        assertEquals("val x = 123", protoLoc.lineContent)
    }

    @Test
    fun testDiagnosticMapping() {
        val location = DiagnosticLocation(
            path = "Test.kt",
            line = 1,
            column = 5
        )
        val diagnostic = CompilerDiagnostic(
            severity = DiagnosticSeverity.ERROR,
            message = "Unresolved reference",
            location = location
        )

        val protoDiag = diagnostic.toProto()
        assertEquals(ProtoSeverity.DIAGNOSTIC_SEVERITY_ERROR, protoDiag.severity)
        assertEquals("Unresolved reference", protoDiag.message)
        assertNotNull(protoDiag.location)
        assertEquals("Test.kt", protoDiag.location.path)
        assertEquals(1, protoDiag.location.line)
        assertEquals(5, protoDiag.location.column)
    }
}
