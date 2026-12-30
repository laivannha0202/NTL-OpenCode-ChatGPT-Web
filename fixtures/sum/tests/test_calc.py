import os
import sys
import unittest

sys.path.insert(0, os.path.join(os.path.dirname(__file__), ".."))
from calc import add


class AddTest(unittest.TestCase):
    def test_positive(self):
        self.assertEqual(add(2, 3), 5)

    def test_zero(self):
        self.assertEqual(add(0, 0), 0)
        self.assertEqual(add(7, 0), 7)

    def test_negative(self):
        self.assertEqual(add(-2, -3), -5)
        self.assertEqual(add(4, -9), -5)


if __name__ == "__main__":
    unittest.main()
