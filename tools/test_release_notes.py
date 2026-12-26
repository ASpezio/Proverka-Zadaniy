"""Контракт текста выпуска для новых и уже установленных клиентов."""
import unittest
from release_notes import legacy_compatible_notes


class ReleaseNotesTest(unittest.TestCase):
    def test_old_client_plain_bullets(self):
        self.assertEqual(
            legacy_compatible_notes('- **SmartArt.** Сохранённый рисунок\n- Обычный пункт\n\nТекст.'),
            '• SmartArt. Сохранённый рисунок\n• Обычный пункт\n\nТекст.\n',
        )

    def test_literal_asterisks_not_removed(self):
        self.assertEqual(
            legacy_compatible_notes('- **Формула.** A*B; файл *.xlsx\n* 2 * 3 = 6'),
            '• Формула. A*B; файл *.xlsx\n• 2 * 3 = 6\n',
        )


if __name__ == '__main__':
    unittest.main()
