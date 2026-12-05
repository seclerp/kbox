package dev.kbox.daemon.compiler

data class CompilerArgInfo(
    val flag: String,
    val description: String,
    val shortName: String? = null,
    val deprecatedName: String? = null,
    val valueDescription: String? = null,
    val delimiter: String? = null,
    val isObsolete: Boolean = false,
    val valueType: CompilerArgValueType = CompilerArgValueType.OTHER,
    val category: CompilerArgCategory = CompilerArgCategory.fromFlag(flag),
    val defaultValue: String? = null
)

enum class CompilerArgValueType {
    BOOLEAN,
    STRING,
    STRING_ARRAY,
    OTHER;

    companion object {
        fun fromFieldType(type: Class<*>): CompilerArgValueType = when (type) {
            java.lang.Boolean.TYPE, java.lang.Boolean::class.java -> BOOLEAN
            String::class.java -> STRING
            Array<String>::class.java -> STRING_ARRAY
            else -> OTHER
        }
    }
}

enum class CompilerArgCategory {
    STANDARD,
    ADVANCED,
    INTERNAL;

    companion object {
        fun fromFlag(flag: String): CompilerArgCategory = when {
            flag.startsWith("-XX") -> INTERNAL
            flag.startsWith("-X") -> ADVANCED
            else -> STANDARD
        }
    }
}
