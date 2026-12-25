# Ktor looks for a logger and Java management classes that phones do not have.
-dontwarn org.slf4j.**
-dontwarn java.lang.management.**

# Unused code goes, names and lines stay: a crash report names the place in the code.
-dontobfuscate
-keepattributes SourceFile,LineNumberTable
