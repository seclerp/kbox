package dev.kbox.daemon.compiler

import dev.kbox.daemon.dynamic.DynamicContext
import java.net.URL
import java.net.URLClassLoader

/**
 * Reads the `@Argument`-annotated compiler arguments from compiler JARs loaded in an isolated classloader.
 *
 * Unlike [KotlinJsCompilerFacade], it only needs the arguments classes and the `Argument` annotation,
 * not the compiler entry points.
 */
class KotlinCompilerArgsReader(compilerJarUrls: Array<URL>): AutoCloseable {
    private val classLoader: URLClassLoader = URLClassLoader(compilerJarUrls, ClassLoader.getPlatformClassLoader())
    private val context: DynamicContext = DynamicContext(classLoader)

    fun readJsArguments(): List<CompilerArgInfo> = readArguments(K2JS_COMPILER_ARGUMENTS_CLASS)

    private fun readArguments(argumentsClassName: String): List<CompilerArgInfo> {
        val argumentsClass = context.findClass(argumentsClassName)
        val argumentAnnotation = context.findClass(ARGUMENT_ANNOTATION_CLASS).asSubclass(Annotation::class.java)
        val defaults = try {
            argumentsClass.getDeclaredConstructor().newInstance()
        } catch (_: ReflectiveOperationException) {
            null
        }
        return CompilerArgsExtractor.extract(argumentsClass, argumentAnnotation, defaults)
    }

    override fun close() {
        classLoader.close()
    }

    private companion object {
        const val ARGUMENT_ANNOTATION_CLASS = "org.jetbrains.kotlin.cli.common.arguments.Argument"
        const val K2JS_COMPILER_ARGUMENTS_CLASS = "org.jetbrains.kotlin.cli.common.arguments.K2JSCompilerArguments"
    }
}
