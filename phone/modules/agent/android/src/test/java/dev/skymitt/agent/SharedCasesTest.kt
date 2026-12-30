package dev.skymitt.agent

import dev.skymitt.agent.safety.Answer
import dev.skymitt.agent.safety.Secrets
import dev.skymitt.agent.safety.Spoken
import dev.skymitt.agent.safety.Words
import org.json.JSONObject
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

/** The same cases as on iPhone, from `phone/shared/cases.json`. */
class SharedCasesTest {
  private val cases = JSONObject(javaClass.getResource("/cases.json")!!.readText())

  private fun <T> check(name: String, results: Map<String, T>, rule: (String) -> T) {
    val group = cases.getJSONObject(name)
    assertEquals(results.keys, group.keys().asSequence().toSet())
    for ((kind, wanted) in results) {
      val texts = group.getJSONArray(kind)
      assertTrue(texts.length() > 0)
      for (i in 0 until texts.length()) assertEquals("$name: “${texts.getString(i)}”", wanted, rule(texts.getString(i)))
    }
  }

  private val yesNo = mapOf("yes" to true, "no" to false)

  @Test fun deletes() = check("deletes", yesNo, Words::deletes)

  @Test fun secretField() = check("secretField", yesNo, Words::isSecretField)

  @Test fun showsSecret() = check("showsSecret", yesNo, Secrets::shows)

  @Test fun stop() = check("stop", yesNo, Spoken::isStop)

  @Test fun end() = check("end", yesNo, Spoken::isEnd)

  @Test fun answer() =
    check("answer", mapOf("yes" to Answer.YES, "no" to Answer.NO, "unclear" to Answer.UNCLEAR), Spoken::answer)
}
