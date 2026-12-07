// Root composite build: lets IntelliJ IDEA auto-import kbox-session-runner when the repo root is opened.
// kbox-session-runner stays a standalone Gradle build and can still be opened on its own.
rootProject.name = "kbox"

includeBuild("kbox-session-runner")
