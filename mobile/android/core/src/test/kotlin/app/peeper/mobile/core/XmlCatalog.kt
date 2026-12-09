package app.peeper.mobile.core

import app.peeper.mobile.core.model.StringCatalog
import app.peeper.mobile.core.model.StringKey
import org.w3c.dom.Document
import org.w3c.dom.Element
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
        fun load(qualifier: String): XmlCatalog =
            XmlCatalog(elements(qualifier).associate { (name, _, text) -> name to unescape(text) })

        /** Keys of the entries that are translated, i.e. not marked `translatable="false"`. */
        fun translatableKeys(qualifier: String): Set<String> =
            elements(qualifier)
                .filter { it.second != "false" }
                .map { it.first }
                .toSet()

        /** Each `<plurals>` entry by name, with the quantities it defines ("one", "other", ...). */
        fun plurals(qualifier: String): Map<String, Set<String>> {
            val nodes = document(qualifier).getElementsByTagName("plurals")
            return (0 until nodes.length).associate { i ->
                val e = nodes.item(i) as Element
                val items = e.getElementsByTagName("item")
                e.getAttribute("name") to (0 until items.length).map { (items.item(it) as Element).getAttribute("quantity") }.toSet()
            }
        }

        private fun document(qualifier: String): Document {
            val file = File(resDir, "values$qualifier/strings.xml")
            require(file.isFile) { "missing ${file.absolutePath}" }
            return DocumentBuilderFactory.newInstance().newDocumentBuilder().parse(file)
        }

        private fun elements(qualifier: String): List<Triple<String, String?, String>> {
            val nodes = document(qualifier).getElementsByTagName("string")
            return (0 until nodes.length).map { i ->
                val e = nodes.item(i) as Element
                val translatable = e.getAttribute("translatable").ifEmpty { null }
                Triple(e.getAttribute("name"), translatable, e.textContent)
            }
        }

        /** The subset of Android string escaping the catalogues use. */
        private fun unescape(s: String): String =
            s.replace("\\n", "\n").replace("\\'", "'").replace("\\\"", "\"")
    }
}
