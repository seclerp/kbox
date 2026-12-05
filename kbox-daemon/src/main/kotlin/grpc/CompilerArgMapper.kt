package dev.kbox.daemon.grpc

import dev.kbox.daemon.compiler.CompilerArgCategory
import dev.kbox.daemon.compiler.CompilerArgInfo
import dev.kbox.daemon.compiler.CompilerArgValueType
import dev.kbox.daemon.proto.compilerArgInfo

fun CompilerArgValueType.toProto(): dev.kbox.daemon.proto.CompilerArgValueType = when (this) {
    CompilerArgValueType.BOOLEAN -> dev.kbox.daemon.proto.CompilerArgValueType.COMPILER_ARG_VALUE_TYPE_BOOLEAN
    CompilerArgValueType.STRING -> dev.kbox.daemon.proto.CompilerArgValueType.COMPILER_ARG_VALUE_TYPE_STRING
    CompilerArgValueType.STRING_ARRAY -> dev.kbox.daemon.proto.CompilerArgValueType.COMPILER_ARG_VALUE_TYPE_STRING_ARRAY
    CompilerArgValueType.OTHER -> dev.kbox.daemon.proto.CompilerArgValueType.COMPILER_ARG_VALUE_TYPE_OTHER
}

fun CompilerArgCategory.toProto(): dev.kbox.daemon.proto.CompilerArgCategory = when (this) {
    CompilerArgCategory.STANDARD -> dev.kbox.daemon.proto.CompilerArgCategory.COMPILER_ARG_CATEGORY_STANDARD
    CompilerArgCategory.ADVANCED -> dev.kbox.daemon.proto.CompilerArgCategory.COMPILER_ARG_CATEGORY_ADVANCED
    CompilerArgCategory.INTERNAL -> dev.kbox.daemon.proto.CompilerArgCategory.COMPILER_ARG_CATEGORY_INTERNAL
}

fun CompilerArgInfo.toProto(): dev.kbox.daemon.proto.CompilerArgInfo =
    compilerArgInfo {
        flag = this@toProto.flag
        description = this@toProto.description
        this@toProto.shortName?.let { shortName = it }
        this@toProto.deprecatedName?.let { deprecatedName = it }
        this@toProto.valueDescription?.let { valueDescription = it }
        this@toProto.delimiter?.let { delimiter = it }
        isObsolete = this@toProto.isObsolete
        valueType = this@toProto.valueType.toProto()
        category = this@toProto.category.toProto()
        this@toProto.defaultValue?.let { defaultValue = it }
    }
