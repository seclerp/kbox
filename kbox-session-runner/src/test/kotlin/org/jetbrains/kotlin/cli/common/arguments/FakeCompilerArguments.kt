package org.jetbrains.kotlin.cli.common.arguments

// The compiled classes of this file are the source of the Rust fixture
// `kbox-session-runner-client/tests/fixtures/fake-args.jar`.
//
// Test-only fakes of the Kotlin compiler's argument classes, declared under their real FQNs.
// They mirror the shape of the real `@Argument` annotation and the
// `K2JSCompilerArguments` -> `CommonCompilerArguments` -> `CommonToolArguments` hierarchy,
// so the session runner can load them from a jar exactly like a real compiler.
// Field initializers only use primitives, strings and arrays.

@Retention(AnnotationRetention.RUNTIME)
@Target(AnnotationTarget.FIELD)
annotation class Argument(
    val value: String,
    val shortName: String = "",
    val deprecatedName: String = "",
    val delimiter: String = ",",
    val valueDescription: String = "",
    val description: String,
    val isObsolete: Boolean = false
)

open class CommonToolArguments {
    @Argument(value = "-help", shortName = "-h", description = "Print a synopsis of standard options.")
    var help: Boolean = false

    @Argument(value = "-version", description = "Display the compiler version.")
    var version: Boolean = false

    @Argument(value = "-verbose", description = "Enable verbose logging output.")
    var verbose: Boolean = false
}

open class CommonCompilerArguments : CommonToolArguments() {
    @Argument(
        value = "-language-version",
        valueDescription = "<version>",
        description = "Provide source compatibility with the specified version of Kotlin."
    )
    var languageVersion: String? = null

    @Argument(
        value = "-opt-in",
        deprecatedName = "-Xopt-in",
        valueDescription = "<fq.name>",
        description = "Enable API usages that require opt-in."
    )
    var optIn: Array<String>? = null

    @Argument(
        value = "-Xplugin",
        valueDescription = "<path>",
        description = "Load plugins from the given classpath."
    )
    var pluginClasspaths: Array<String> = arrayOf("plugin-a.jar", "plugin-b.jar")

    @Argument(
        value = "-XXLanguage",
        valueDescription = "<[+-]LanguageFeature>",
        description = "Enable or disable a specific language feature."
    )
    var manuallyConfiguredFeatures: Array<String>? = null

    @Argument(value = "-Xuse-k2", description = "Compile using the K2 compiler.", isObsolete = true)
    var useK2: Boolean = false

    @Argument(value = "-Xfake-int-option", description = "Fake option with a non-string, non-boolean type.")
    var fakeIntOption: Int = 42

    @Argument(value = "-target", description = "Common placeholder overridden by the JS arguments.")
    var commonTarget: String? = "common"
}

open class K2JSCompilerArguments : CommonCompilerArguments() {
    @Argument(
        value = "-target",
        valueDescription = "{ es5, es2015 }",
        description = "Generate JS files for the specified ECMA version."
    )
    var target: String? = "es5"

    @Argument(
        value = "-libraries",
        valueDescription = "<path>",
        delimiter = ":",
        description = "Paths to Kotlin libraries with .meta.js and .kjsm files, separated by the system path separator."
    )
    var libraries: String? = null

    @Argument(
        value = "-ir-output-name",
        delimiter = "",
        description = "Base name of generated files."
    )
    var outputName: String? = null

    @Argument(value = "-Xir-per-module", description = "Generate one .js file per module.")
    var irPerModule: Boolean = false

    @Argument(
        value = "-Xinclude",
        delimiter = ";",
        valueDescription = "<path>",
        description = "Path to an intermediate library that should be processed."
    )
    var includes: Array<String> = arrayOf("a.klib", "b.klib")
}
