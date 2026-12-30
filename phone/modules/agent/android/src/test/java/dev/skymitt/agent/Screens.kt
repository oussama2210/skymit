package dev.skymitt.agent

import dev.skymitt.agent.core.*
// Kotlin has another Target.
import dev.skymitt.agent.core.Target

internal fun item(
  number: Int,
  name: String,
  role: Role = Role.BUTTON,
  value: String = "",
  isPassword: Boolean = false,
  isFocused: Boolean = false,
) = Item(
  number, role, name, value, Box(0, number * 100, 100, number * 100 + 80),
  isPassword = isPassword, isFocused = isFocused, canTap = role != Role.TEXT,
)

/** #4, the delete button, is at 0..100, 400..480 of 1000 x 1000. */
internal fun screen(
  items: List<Item> = listOf(
    item(1, "Send"), item(2, "Pay now"), item(3, "Search", Role.FIELD), item(4, "Delete"),
    item(5, "Supprimer la photo"), item(6, "Password", Role.FIELD, isPassword = true), item(7, "Card number", Role.FIELD),
  ),
  app: String = "test.app",
  title: String = "Test",
  isSystemQuestion: Boolean = false,
) = ScreenView(1, app, "Test", title, 1000, 1000, items, isSystemQuestion)
