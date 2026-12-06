ALTER TABLE company_profiles
    ADD COLUMN short_name TEXT CHECK (short_name IS NULL OR length(short_name) <= 100),
    ADD COLUMN invoice_title TEXT CHECK (invoice_title IS NULL OR length(invoice_title) <= 200),
    ADD COLUMN tax_number TEXT CHECK (tax_number IS NULL OR length(tax_number) <= 32),
    ADD COLUMN invoice_address TEXT CHECK (invoice_address IS NULL OR length(invoice_address) <= 500),
    ADD COLUMN invoice_phone TEXT CHECK (invoice_phone IS NULL OR length(invoice_phone) <= 50),
    ADD COLUMN invoice_email TEXT CHECK (invoice_email IS NULL OR length(invoice_email) <= 254),
    ADD COLUMN bank_name TEXT CHECK (bank_name IS NULL OR length(bank_name) <= 200),
    ADD COLUMN bank_account_name TEXT CHECK (bank_account_name IS NULL OR length(bank_account_name) <= 200),
    ADD COLUMN bank_account_no TEXT CHECK (bank_account_no IS NULL OR length(bank_account_no) <= 64);
