package app.peeper.mobile.core

import app.peeper.mobile.core.model.StringCatalog
import app.peeper.mobile.core.model.StringKey
import java.io.File
import javax.xml.parsers.DocumentBuilderFactory

/** Reads the app's real `strings.xml` files so tests exercise the shipped wording. */
class XmlCatalog private constructor(private val strings: Map<String, String>) : StringCatalog {

    val keys: Set<String> get() = strings.keys

    override fun get(key: StringKey, vararg args: String): String {
        val raw = strings[key.resName] ?: error("missing string ${key.resName}")
        return if (args.isEmpty()) raw else String.format(raw, *args)
    }

    companion object {
        private val resDir = File("../app/src/main/res")

        /** [qualifier] is "" for the default (Vietnamese) catalogue or "-en". */
        fun load(qualifier: String): XmlCatalog = parse(File(resDir, "values$qualifier/strings.xml"))

        /** Keys of the entries that are translated, i.e. not marked `translatable="false"`. */
        fun translatableKeys(qualifier: String): Set<String> =
            elements(File(resDir, "values$qualifier/strings.xml"))
                .filter { it.second != "false" }
                .map { it.first }
                .toSet()

        private fun parse(file: File): XmlCatalog =
            XmlCatalog(elements(file).associate { (name, _, text) -> name to unescape(text) })

        private fun elements(file: File): List<Triple<String, String?, String>> {
            require(file.isFile) { "missing ${file.absolutePath}" }
            val doc = DocumentBuilderFactory.newInstance().newDocumentBuilder().parse(file)
            val nodes = doc.getElementsByTagName("string")
            return (0 until nodes.length).map { i ->
                val e = nodes.item(i) as org.w3c.dom.Element
                val translatable = e.getAttribute("translatable").ifEmpty { null }
                Triple(e.getAttribute("name"), translatable, e.textContent)
            }
        }

        /** The subset of Android string escaping the catalogues use. */
        private fun unescape(s: String): String =
            s.replace("\\n", "\n").replace("\\'", "'").replace("\\\"", "\"")
    }
}
