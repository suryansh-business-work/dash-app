//! A payslip as a PDF: the same paper from the HR desk and from the person's own page in the Employee portal. Both keep
//! the salary of a month with the same fields, so the paper is made here from those and each portal only finds the
//! record it may show.

use crate::calendar::{day_name, month_name};
use crate::error::ApiResult;
use crate::money::money;
use crate::pdf::{self, Column, Image, Pdf, Printed, Row};
use crate::tenancy;
use mongodb::Database;
use serde_json::{Map, Value};

type Values = Map<String, Value>;

pub struct Payslip<'a> {
    pub organization: &'a str,
    /// Its logo above its name; `None` without one that a paper can show.
    pub logo: Option<Image>,
    /// Its address and who to ask in HR, as HR's settings have them; empty for none.
    pub address: &'a str,
    pub contact: &'a str,
    pub currency: &'a str,
    /// The salary of the month: HR's payroll line, or the released payslip of the Employee portal.
    pub salary: &'a Values,
    /// The person's record, for the job and the bank account; `None` when there is none (any more).
    pub person: Option<&'a Values>,
    /// At the foot of every page ("Draft, not released"); empty for none.
    pub banner: &'a str,
}

fn text<'a>(v: &'a Values, key: &str) -> &'a str {
    v.get(key).and_then(Value::as_str).unwrap_or_default()
}

fn number(v: &Values, key: &str) -> f64 {
    v.get(key).and_then(Value::as_f64).unwrap_or_default()
}

/// The lines of a JSON text field (`breakdown`, `adjustments`).
fn lines(v: &Values, key: &str) -> Vec<Values> {
    serde_json::from_str(text(v, key)).unwrap_or_default()
}

/// "Incentive (90% of target)", "Travel (Client visit)".
fn label(line: &Values) -> String {
    let more = match line.get("percent").and_then(Value::as_f64) {
        Some(p) => format!("{p}% of target"),
        None => text(line, "note").to_owned(),
    };
    let name = text(line, "label");
    if more.is_empty() {
        name.to_owned()
    } else {
        format!("{name} ({more})")
    }
}

impl Payslip<'_> {
    /// The file's name and bytes, or 422 when a name in it has letters the PDF cannot print.
    pub fn pdf(&self) -> ApiResult<(String, Vec<u8>)> {
        let parts = [
            "payslip",
            text(self.salary, "month"),
            text(self.salary, "employeeCode"),
        ];
        let parts: Vec<&str> = parts.into_iter().filter(|p| !p.is_empty()).collect();
        let bytes = pdf::or_print(self.print(), "payslip")?;
        Ok((format!("{}.pdf", parts.join("-")), bytes))
    }

    /// What stands above the amounts, label and value.
    fn facts(&self) -> Vec<(&'static str, String)> {
        let s = self.salary;
        let of = |key| self.person.map(|p| text(p, key)).unwrap_or_default();
        // The Employee portal keeps only the last characters of these numbers.
        let number_of = |whole, masked| match of(whole) {
            "" => of(masked).replace('•', "*"),
            n => n.to_owned(),
        };
        let department = Some(text(s, "department")).filter(|d| !d.is_empty());
        let unpaid = match number(s, "lopDays") {
            0.0 => String::new(),
            days => format!(" ({days} unpaid)"),
        };
        let days = number(s, "payableDays");
        let bank = [of("bankAccountMasked"), of("ifsc")].join(" ");
        let payment = match (text(s, "payStatus"), text(s, "payReference")) {
            ("paid", "") => "Paid".to_owned(),
            ("paid", reference) => format!("Paid, reference {reference}"),
            _ => String::new(),
        };
        let all = [
            ("Employee", text(s, "employeeName").to_owned()),
            (
                "Days paid",
                format!("{days} of {}{unpaid}", number(s, "daysInMonth")),
            ),
            ("Employee code", text(s, "employeeCode").to_owned()),
            ("Pay date", day_name(text(s, "payOn"))),
            ("Job title", of("jobTitle").to_owned()),
            ("Payment", payment),
            (
                "Department",
                department.unwrap_or_else(|| of("department")).to_owned(),
            ),
            ("Bank account on record", bank.trim().replace('•', "*")),
            ("Date of joining", day_name(of("joinDate"))),
            ("Tax ID", number_of("pan", "panMasked")),
            ("Social security number", number_of("uan", "uanMasked")),
        ];
        all.into_iter().filter(|(_, v)| !v.is_empty()).collect()
    }

    fn print(&self) -> Printed<Vec<u8>> {
        let s = self.salary;
        let month = month_name(text(s, "month"));
        let mut p = Pdf::new();
        if let Some(logo) = &self.logo {
            p.image(logo);
        }
        p.line(self.organization, true, 16.0)?;
        for line in self.address.lines().chain([self.contact]) {
            if !line.trim().is_empty() {
                p.line(line.trim(), false, 9.5)?;
            }
        }
        p.down(4.0);
        p.line(&format!("Payslip for {month}"), false, 12.0)?;
        p.rule();
        let column = |title, share, right| Column {
            title,
            share,
            right,
        };
        let pair = [column("", 1.2, false), column("", 2.0, false)];
        let facts = self.facts();
        let rows = facts.chunks(2).map(|two| {
            let cells = two
                .iter()
                .flat_map(|(label, value)| [(*label).to_owned(), value.clone()]);
            Row {
                cells: cells.collect(),
                bold: false,
            }
        });
        p.table(
            &[pair[0], pair[1], pair[0], pair[1]],
            &rows.collect::<Vec<_>>(),
            10.0,
        )?;
        let mut paid = lines(s, "breakdown");
        paid.extend(lines(s, "adjustments"));
        let amount = |v: f64| money(v, self.currency);
        for (title, kind, total, key) in [
            ("Earnings", "earning", "Gross pay", "gross"),
            ("Deductions", "deduction", "Total deductions", "deductions"),
            (
                "Paid by the employer on top of the salary",
                "employer",
                "",
                "",
            ),
        ] {
            let of_kind = paid.iter().filter(|l| text(l, "kind") == kind);
            let mut rows: Vec<Row> = of_kind
                .map(|l| Row::new([label(l), amount(number(l, "amount"))]))
                .collect();
            if !key.is_empty() {
                rows.push(Row::total([total.into(), amount(number(s, key))]));
            }
            if !rows.is_empty() {
                p.down(10.0);
                let columns = [column(title, 4.0, false), column("Amount", 1.0, true)];
                p.table(&columns, &rows, 10.5)?;
            }
        }
        p.rule();
        let net = amount(number(s, "net"));
        p.line(&format!("Net pay: {net}"), true, 14.0)?;
        if s.get("held").and_then(Value::as_bool) == Some(true) {
            p.line("This salary is on hold and not paid yet.", false, 10.0)?;
        }
        p.down(6.0);
        p.line("Made by the system; it needs no signature.", false, 9.0)?;
        p.finish(&format!("Payslip {month}"), self.banner)
    }
}

/// The organization's logo as a paper shows it.
pub async fn logo(db: &Database, org: &str) -> ApiResult<Option<Image>> {
    let found = tenancy::logo(db, org).await?;
    Ok(found.and_then(|(_, bytes)| pdf::picture(&bytes)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn values(v: &Value) -> Values {
        v.as_object().unwrap().clone()
    }

    fn salary() -> Values {
        values(&json!({
            "month": "2026-11", "employeeName": "Asha Rao", "employeeCode": "EMP-0042", "payOn": "2026-11-30",
            "daysInMonth": 30, "payableDays": 28.5, "lopDays": 1.5, "gross": 123_500, "deductions": 1800, "net": 121_700,
            "payStatus": "paid", "payReference": "UTR-7",
            "breakdown": r#"[{"label":"Basic","kind":"earning","amount":100000},{"label":"Incentive","kind":"earning","amount":23000,"targetLinked":true,"percent":92.5},{"label":"PF","kind":"deduction","amount":1800},{"label":"Employer PF","kind":"employer","amount":1800}]"#,
            "adjustments": r#"[{"label":"Travel","kind":"earning","amount":500,"note":"Client visit"}]"#,
        }))
    }

    /// The words of the PDF, in the order they are drawn.
    fn read(pdf: &[u8]) -> String {
        let text: String = pdf.iter().map(|b| char::from(*b)).collect();
        let shown = text.split(" Td (").skip(1);
        let words: Vec<&str> = shown.filter_map(|t| t.split(") Tj").next()).collect();
        words.join(" ").replace('\\', "")
    }

    fn slip<'a>(salary: &'a Values, person: Option<&'a Values>, banner: &'a str) -> Payslip<'a> {
        Payslip {
            organization: "Acme",
            logo: None,
            address: "",
            contact: "",
            currency: "INR",
            salary,
            person,
            banner,
        }
    }

    #[test]
    fn prints_the_person_the_amounts_and_the_payment() {
        let person = values(&json!({
            "jobTitle": "Designer", "department": "Studio", "joinDate": "2024-04-01", "bankAccountMasked": "•••• 7777", "ifsc": "HDFC0001234",
        }));
        let s = salary();
        let (name, bytes) = slip(&s, Some(&person), "").pdf().unwrap();
        assert_eq!(name, "payslip-2026-11-EMP-0042.pdf");
        let text = read(&bytes);
        for part in [
            "Acme Payslip for November 2026",
            "Employee Asha Rao Days paid 28.5 of 30 (1.5 unpaid)",
            "Pay date 30 November 2026",
            "Job title Designer Payment Paid, reference UTR-7",
            "Date of joining 1 April 2024",
            "Incentive (92.5% of target) Rs. 23,000",
            "Travel (Client visit) Rs. 500 Gross pay Rs. 1,23,500",
            "PF Rs. 1,800 Total deductions Rs. 1,800",
            "Employer PF Rs. 1,800",
            "Net pay: Rs. 1,21,700",
            "Page 1 of 1",
        ] {
            assert!(text.contains(part), "{part}: {text}");
        }
        for word in ["Studio", "****", "7777", "HDFC0001234"] {
            assert!(text.contains(word), "{word}: {text}");
        }
        assert!(!text.contains("on hold"));
    }

    #[test]
    fn prints_the_company_and_the_numbers_of_the_person() {
        let s = salary();
        let whole = values(&json!({ "pan": "ABCDE1234F", "uan": "100200300400" }));
        let mut paper = slip(&s, Some(&whole), "");
        paper.logo = Some((vec![0xFF, 0xD8, 0xFF], 20, 10));
        paper.address = "12 Park Road\n\nPune 411001";
        paper.contact = "hr@acme.com";
        let bytes = paper.pdf().unwrap().1;
        assert!(bytes.windows(6).any(|w| w == b"/I1 Do"), "the logo");
        let text = read(&bytes);
        for part in [
            "Acme 12 Park Road Pune 411001 hr@acme.com Payslip for",
            "Tax ID ABCDE1234F",
            "100200300400",
        ] {
            assert!(text.contains(part), "{part}: {text}");
        }
        let masked = values(&json!({ "panMasked": "•••• 234F" }));
        let text = read(&slip(&s, Some(&masked), "").pdf().unwrap().1);
        assert!(text.contains("Tax ID **** 234F"), "{text}");
    }

    #[test]
    fn a_bare_held_draft_still_prints() {
        let s = values(
            &json!({ "month": "2026-12", "employeeName": "Ravi", "held": true, "payStatus": "failed", "breakdown": "broken", "department": "Field" }),
        );
        let (name, bytes) = slip(&s, None, "Draft, not released").pdf().unwrap();
        assert_eq!(name, "payslip-2026-12.pdf");
        let text = read(&bytes);
        for part in [
            "Department Field",
            "Gross pay Rs. 0",
            "Net pay: Rs. 0",
            "on hold",
            "Draft, not released",
        ] {
            assert!(text.contains(part), "{part}: {text}");
        }
        assert!(!text.contains("employer") && !text.contains("Payment"));
        let mut paid = s.clone();
        paid.insert("payStatus".into(), json!("paid"));
        assert!(read(&slip(&paid, None, "").pdf().unwrap().1).contains("Payment Paid"));
    }

    #[test]
    fn refuses_a_name_it_cannot_print() {
        let mut s = salary();
        s.insert("employeeName".into(), json!("आशा"));
        let e = slip(&s, None, "").pdf().unwrap_err();
        assert!(e.message.contains("“आ”") && e.message.contains("this payslip"));
    }
}
