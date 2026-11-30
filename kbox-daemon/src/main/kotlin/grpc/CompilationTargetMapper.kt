package dev.kbox.daemon.grpc

import dev.kbox.daemon.compiler.CompilerTarget as DaemonCompilerTarget;
import dev.kbox.daemon.proto.CompilerTarget as ProtoCompilerTarget;

fun ProtoCompilerTarget.toTargetOrNull(): DaemonCompilerTarget? = when (this) {
    ProtoCompilerTarget.COMPILER_TARGET_JS -> DaemonCompilerTarget.JS
    ProtoCompilerTarget.COMPILER_TARGET_UNSPECIFIED, ProtoCompilerTarget.UNRECOGNIZED -> null
}

