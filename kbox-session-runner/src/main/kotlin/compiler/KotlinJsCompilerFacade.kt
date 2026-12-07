package dev.kbox.session.runner.compiler

import dev.kbox.session.runner.dynamic.DynamicCompilerLocation
import dev.kbox.session.runner.dynamic.DynamicContext
import dev.kbox.session.runner.dynamic.DynamicK2JSCompiler
import dev.kbox.session.runner.dynamic.DynamicMessageCollector
import dev.kbox.session.runner.dynamic.DynamicParseCommandLineArguments
import java.net.URL
import java.net.URLClassLoader

class KotlinJsCompilerFacade(compilerJarUrls: Array<URL>): AutoCloseable {
    private val classLoader: URLClassLoader = URLClassLoader(compilerJarUrls, ClassLoader.getPlatformClassLoader())
    private val context: DynamicContext = DynamicContext(classLoader)
    private val compiler: DynamicK2JSCompiler = context.createInstance()
    private val parseCliArgs: DynamicParseCommandLineArguments = context.wrapStatic()
    private val emptyServices: Any = context.getStaticField("org.jetbrains.kotlin.config.Services", "EMPTY")
        ?: error("Services.EMPTY not found")

    data class CompilationResult(
        val exitCode: Int,
        val diagnostics: List<CompilerDiagnostic>
    )

    fun compile(args: List<String>): CompilationResult {
        val diagnostics = mutableListOf<CompilerDiagnostic>()

        fun reportDiagnostic(severityName: String, message: String, locationFacade: DynamicCompilerLocation?) {
            val severity = DiagnosticSeverity.fromSeverityName(severityName)
            val location = locationFacade?.let {
                DiagnosticLocation(
                    path = it.getPath(),
                    line = it.getLine(),
                    column = it.getColumn(),
                    lineEnd = it.getLineEnd(),
                    columnEnd = it.getColumnEnd(),
                    lineContent = it.getLineContent()
                )
            }
            diagnostics.add(CompilerDiagnostic(severity, message, location))
        }

        val collector = context.implementCallback<DynamicMessageCollector>(object : DynamicMessageCollector {
            override fun report(severity: Any, message: String, location: DynamicCompilerLocation?) {
                val severityName = (severity as? Enum<*>)?.name
                    ?: try { severity.javaClass.getMethod("name").invoke(severity) as String } catch (_: Exception) { severity.toString() }
                reportDiagnostic(severityName, message, location)
            }

            override fun hasErrors(): Boolean = diagnostics.any { it.severity.isError }

            override fun clear() {
                diagnostics.clear()
            }
        })

        val arguments = compiler.createArguments()
        parseCliArgs.parseCommandLineArguments(args, arguments, false)

        try {
            val errorsField = arguments.javaClass.getField("errors")
            val errorsObj = errorsField.get(arguments)
            if (errorsObj != null) {
                val errorMessages = parseCliArgs.validateArgumentsAllErrors(errorsObj)
                if (!errorMessages.isNullOrEmpty()) {
                    for (err in errorMessages) {
                        reportDiagnostic("ERROR", err, null)
                    }
                    return CompilationResult(exitCode = 1, diagnostics = diagnostics)
                }
            }
        } catch (_: Exception) {
            // If argument errors check fails, proceed to exec
        }

        val exitCode = compiler.exec(collector, emptyServices, arguments)
        return CompilationResult(exitCode.getCode(), diagnostics)
    }

    override fun close() {
        classLoader.close()
    }
}