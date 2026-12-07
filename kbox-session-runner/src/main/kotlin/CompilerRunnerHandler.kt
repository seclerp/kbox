package dev.kbox.session.runner

import dev.kbox.session.runner.compiler.CompilerTarget
import dev.kbox.session.runner.compiler.KotlinJsCompilerFacade
import kotlin.system.measureTimeMillis

/**
 * Runs compile steps on one [KotlinJsCompilerFacade] shared by every step of a Run. Compiler stdout is
 * captured through [router], which is installed once as `System.out`; this handler never swaps it.
 */
class CompilerRunnerHandler(
    private val facade: KotlinJsCompilerFacade,
    private val router: StdoutRouter
) : RunnerHandler {

    override fun compile(params: CompileParams): CompileResult {
        when (params.target.toDomain()) {
            CompilerTarget.JS -> Unit
        }
        val captured: Captured<KotlinJsCompilerFacade.CompilationResult>
        val elapsed = measureTimeMillis {
            captured = try {
                router.capture { facade.compile(params.args) }
            } catch (e: Exception) {
                throw executionFailed(e)
            } catch (e: LinkageError) {
                throw executionFailed(e)
            }
        }
        val result = captured.value
        return CompileResult(
            exitCode = result.exitCodeValue,
            diagnostics = result.diagnostics.map { it.toWire() },
            stdout = captured.text,
            timeMs = elapsed.coerceIn(0L, UInt.MAX_VALUE.toLong()).toUInt()
        )
    }

    private fun executionFailed(e: Throwable): Exception {
        e.printStackTrace(System.err)
        return CompilationExecutionException("Compilation execution failed: ${e.message ?: e.javaClass.name}", e)
    }
}

class CompilationExecutionException(message: String, cause: Throwable) : RuntimeException(message, cause)
