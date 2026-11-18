package dev.kbox.daemon.dynamic

@DynamicType("org.jetbrains.kotlin.cli.common.ExitCode")
interface DynamicExitCode {
    fun name(): String
    fun getCode(): Int
}