"""Unit tests for Android build helper utilities."""

import unittest

from scripts import android


class AndroidHelpersTests(unittest.TestCase):
    def test_parse_java_properties(self) -> None:
        props = """
        # comment
        ! bang comment
        ANDROID_PLATFORM=36
        ANDROID_NDK = 30.0.16248370

        invalid_line_without_equals
        """
        self.assertEqual(
            android.parse_java_properties(props),
            {
                "ANDROID_PLATFORM": "36",
                "ANDROID_NDK": "30.0.16248370",
            },
        )

    def test_abi_and_rust_target_for_arch(self) -> None:
        self.assertEqual(android.abi_for_arch("aarch64"), "arm64-v8a")
        self.assertEqual(android.abi_for_arch("x86_64"), "x86_64")
        self.assertEqual(
            android.rust_target_for_arch("aarch64"),
            "aarch64-linux-android",
        )
        self.assertEqual(
            android.rust_target_for_arch("x86_64"),
            "x86_64-linux-android",
        )

    def test_unsupported_arch_raises(self) -> None:
        with self.assertRaises(ValueError):
            android.abi_for_arch("armv7")
        with self.assertRaises(ValueError):
            android.rust_target_for_arch("armv7")


if __name__ == "__main__":
    unittest.main()
