package dev.kbox.session.runner

import kotlinx.serialization.json.Json

/**
 * The JSON codec of the runner wire protocol. Keep the kotlinx defaults: unknown keys and unknown
 * enum values must be rejected, and `null` defaults must stay omitted on encode, so that the lines
 * match the Rust side byte for byte.
 */
val RunnerJson: Json = Json
