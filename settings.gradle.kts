// Root composite build: lets IntelliJ IDEA auto-import kbox-daemon when the repo root is opened.
// kbox-daemon stays a standalone Gradle build and can still be opened on its own.
rootProject.name = "kbox"

includeBuild("kbox-daemon")
