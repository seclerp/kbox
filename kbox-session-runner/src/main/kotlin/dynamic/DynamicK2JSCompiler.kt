package dev.kbox.session.runner.dynamic

@DynamicType("org.jetbrains.kotlin.cli.js.K2JSCompiler")
interface DynamicK2JSCompiler {
    fun createArguments(): Any
    fun exec(messageCollector: Any, services: Any, arguments: Any): DynamicExitCode
}