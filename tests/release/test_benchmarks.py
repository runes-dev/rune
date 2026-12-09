import pathlib
import unittest

ROOT = pathlib.Path(__file__).resolve().parents[2]
SCRIPT = ROOT / "benchmarks" / "run.sh"


class BenchmarkTest(unittest.TestCase):
    def test_measure_simple_output_columns(self) -> None:
        output_line = next(
            line.strip()
            for line in SCRIPT.read_text(encoding="utf-8").splitlines()
            if line.strip().startswith("echo \"| ${label} ")
            and "${parity} |" in line
            and "${label} | n/a | n/a" in line
        )
        row = output_line.removeprefix('echo "').removesuffix('" >> "$row_file"')
        columns = [column.strip() for column in row.strip("|").split("|")]
        self.assertEqual(len(columns), 8)
        self.assertEqual(columns[3], "${r_m} s")
        self.assertEqual(columns[4], "${c_m} s")
        self.assertEqual(columns[5], "n/a")


if __name__ == "__main__":
    unittest.main()
