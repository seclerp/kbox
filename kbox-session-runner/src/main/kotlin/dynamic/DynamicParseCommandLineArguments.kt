package dev.kbox.session.runner.dynamic

@DynamicType("org.jetbrains.kotlin.cli.common.arguments.ParseCommandLineArgumentsKt")
interface DynamicParseCommandLineArguments {
    @DynamicMethod(isStatic = true)
    fun parseCommandLineArguments(args: List<String>, arguments: Any, ignoreErrors: Boolean = false)

    @DynamicMethod(isStatic = true)
    fun validateArgumentsAllErrors(errors: Any): List<String>?
}