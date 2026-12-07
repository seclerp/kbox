package dev.kbox.session.runner.compiler

import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertTrue

class CompilerDiagnosticTest {
    @Test
    fun testDiagnosticModel() {
        val loc = DiagnosticLocation(
            path = "foo.kt",
            line = 10,
            column = 5,
            lineEnd = 10,
            columnEnd = 15,
            lineContent = "val a = 1"
        )
        val diag = CompilerDiagnostic(
            severity = DiagnosticSeverity.ERROR,
            message = "Syntax error",
            location = loc
        )
        assertEquals(DiagnosticSeverity.ERROR, diag.severity)
        assertTrue(diag.severity.isError)
        assertFalse(diag.severity.isWarning)
        assertEquals("foo.kt", diag.location?.path)
        assertEquals(10, diag.location?.line)
        assertEquals(5, diag.location?.column)

        val warningSeverity = DiagnosticSeverity.fromSeverityName("WARNING")
        assertEquals(DiagnosticSeverity.WARNING, warningSeverity)
        assertTrue(warningSeverity.isWarning)
        assertFalse(warningSeverity.isError)

        val strongWarning = DiagnosticSeverity.fromSeverityName("STRONG_WARNING")
        assertEquals(DiagnosticSeverity.STRONG_WARNING, strongWarning)
        assertTrue(strongWarning.isWarning)

        val unknownSeverity = DiagnosticSeverity.fromSeverityName("NON_EXISTENT")
        assertEquals(DiagnosticSeverity.OTHER, unknownSeverity)

        val resultSuccess = KotlinJsCompilerFacade.CompilationResult("OK", 0, "All good", listOf())
        assertTrue(resultSuccess.isSuccess)
        assertFalse(resultSuccess.hasErrors)

        val resultFailure = KotlinJsCompilerFacade.CompilationResult("COMPILATION_ERROR", 1, "Failed", listOf(diag))
        assertFalse(resultFailure.isSuccess)
        assertTrue(resultFailure.hasErrors)
    }
}
