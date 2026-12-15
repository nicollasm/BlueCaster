"""Local tests, with no device/driver operations."""
import unittest
from pathlib import Path

from build import check_models, model_lines, source_archive


class ProfileTests(unittest.TestCase):
    def test_exact_hardware_ids_only(self):
        ids = model_lines()
        check_models(ids)
        self.assertEqual(len(ids.splitlines()), 3)
        for profile, section in (("110b", "Device"), ("110e", "Avrcp"), ("110c", "Idle")):
            expected = (rf"LdacA2dp_{section}, BTHENUM\{{0000{profile}-0000-1000-8000-00805f9b34fb}}"
                        "_VID&0002054c_PID&0df0")
            self.assertIn(expected, ids)

    def test_fails_closed_on_broad_or_incomplete_bindings(self):
        ids = model_lines()
        for bad in (ids + "\n%Other%=Driver, USB\\VID_8087&PID_0032",
                    ids.replace("_VID&0002054c_PID&0df0", ""),
                    ids.replace("110b", "111e"), ids.replace("110e", "110c"),
                    ids.replace("0df0", "ffff"), ids.replace("LdacA2dp_Idle", "LdacA2dp_Device"),
                    ids.splitlines()[0]):
            with self.subTest(models=bad), self.assertRaises(ValueError):
                check_models(bad)

    def test_does_not_extract_untrusted_zip(self):
        with self.assertRaisesRegex(ValueError, "SHA-256"):
            source_archive(Path(__file__))


if __name__ == "__main__":
    unittest.main()
