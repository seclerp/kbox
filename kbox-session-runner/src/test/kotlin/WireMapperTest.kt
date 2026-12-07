package dev.kbox.session.runner

import dev.kbox.session.runner.compiler.CompilerDiagnostic
import dev.kbox.session.runner.compiler.CompilerTarget
import dev.kbox.session.runner.compiler.DiagnosticLocation
import dev.kbox.session.runner.compiler.DiagnosticSeverity
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertNull

class WireMapperTest {

    @Test
    fun testTargetMapping() {
        assertEquals(WireTarget.Js, CompilerTarget.JS.toWire())
        assertEquals(CompilerTarget.JS, WireTarget.Js.toDomain())
    }

    @Test
    fun testSeverityMapping() {
        assertEquals(WireSeverity.Info, DiagnosticSeverity.INFO.toWire())
        assertEquals(WireSeverity.Warning, DiagnosticSeverity.WARNING.toWire())
        assertEquals(WireSeverity.StrongWarning, DiagnosticSeverity.STRONG_WARNING.toWire())
        assertEquals(WireSeverity.Error, DiagnosticSeverity.ERROR.toWire())
        assertEquals(WireSeverity.Exception, DiagnosticSeverity.EXCEPTION.toWire())
        assertEquals(WireSeverity.Logging, DiagnosticSeverity.LOGGING.toWire())
        assertEquals(WireSeverity.Output, DiagnosticSeverity.OUTPUT.toWire())
        assertEquals(WireSeverity.Other, DiagnosticSeverity.OTHER.toWire())

        assertEquals(DiagnosticSeverity.INFO, WireSeverity.Info.toDomain())
        assertEquals(DiagnosticSeverity.WARNING, WireSeverity.Warning.toDomain())
        assertEquals(DiagnosticSeverity.STRONG_WARNING, WireSeverity.StrongWarning.toDomain())
        assertEquals(DiagnosticSeverity.ERROR, WireSeverity.Error.toDomain())
        assertEquals(DiagnosticSeverity.EXCEPTION, WireSeverity.Exception.toDomain())
        assertEquals(DiagnosticSeverity.LOGGING, WireSeverity.Logging.toDomain())
        assertEquals(DiagnosticSeverity.OUTPUT, WireSeverity.Output.toDomain())
        assertEquals(DiagnosticSeverity.OTHER, WireSeverity.Other.toDomain())
    }

    @Test
    fun testLocationMapping() {
        val location = DiagnosticLocation(
            path = "/path/to/File.kt",
            line = 42,
            column = 10,
            lineEnd = 43,
            columnEnd = 25,
            lineContent = "val x = 123"
        )

        val wire = location.toWire()
        assertEquals(
            WireLocation("/path/to/File.kt", 42u, 10u, 43u, 25u, "val x = 123"),
            wire
        )
        assertEquals(location, wire.toDomain())
    }

    @Test
    fun testLocationWithoutLineContentMapping() {
        val location = DiagnosticLocation(path = "Test.kt", line = 1, column = 5)

        val wire = location.toWire()
        assertEquals(WireLocation("Test.kt", 1u, 5u, 1u, 5u, null), wire)
        assertNull(wire.lineContent)
        assertEquals(location, wire.toDomain())
    }

    @Test
    fun testNullPathIsSentAsEmptyString() {
        val location = DiagnosticLocation(path = null, line = 3, column = 4)

        val wire = location.toWire()
        assertEquals("", wire.path)
        assertEquals(null, wire.toDomain().path)
    }

    @Test
    fun testNegativePositionsAreClampedToZero() {
        val location = DiagnosticLocation(
            path = "Test.kt",
            line = -1,
            column = -2,
            lineEnd = -3,
            columnEnd = -4,
            lineContent = null
        )

        val wire = location.toWire()
        assertEquals(WireLocation("Test.kt", 0u, 0u, 0u, 0u, null), wire)
    }

    @Test
    fun testDiagnosticWithLocationMapping() {
        val diagnostic = CompilerDiagnostic(
            severity = DiagnosticSeverity.ERROR,
            message = "Unresolved reference",
            location = DiagnosticLocation(path = "Test.kt", line = 1, column = 5, lineContent = "foo()")
        )

        val wire = diagnostic.toWire()
        assertEquals(
            WireDiagnostic(
                WireSeverity.Error,
                "Unresolved reference",
                WireLocation("Test.kt", 1u, 5u, 1u, 5u, "foo()")
            ),
            wire
        )
        assertEquals(diagnostic, wire.toDomain())
    }

    @Test
    fun testDiagnosticWithoutLocationMapping() {
        val diagnostic = CompilerDiagnostic(severity = DiagnosticSeverity.LOGGING, message = "Compilation finished")

        val wire = diagnostic.toWire()
        assertEquals(WireDiagnostic(WireSeverity.Logging, "Compilation finished", null), wire)
        assertNull(wire.location)
        assertEquals(diagnostic, wire.toDomain())
    }
}
