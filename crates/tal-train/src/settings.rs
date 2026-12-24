//! The settings of a training run.
//!
//! Everything in `Settings`, together with the data file, decides what
//! network comes out, down to the last byte. The number of threads is not in
//! here, because it only decides how long it takes (see `parallel`).

/// The settings that decide the result. The defaults are the ones in
/// `docs/phase2-design.md`, sections 5.6 and 6.3.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Settings {
    /// How many examples to train on, from the start of the data file.
    pub train: u64,
    /// How many examples to set aside for validation, from its end.
    pub validation: u64,
    /// How many times to go through the training examples.
    pub passes: u32,
    /// How many examples are averaged before the weights change once. This is
    /// the most a batch may hold; see `data::Batches`.
    pub batch: u32,
    /// How many examples are read into memory and shuffled at a time.
    pub block: u64,
    /// The learning rate at the first step and at the last step.
    pub first_rate: f64,
    pub last_rate: f64,
    /// How strongly weights are pulled towards zero.
    pub decay: f64,
    /// 1 = train on the teacher's score only, 0 = on the game result only.
    pub lambda: f64,
    /// The starting number for all random choices.
    pub seed: u64,
}

/// The settings given on the command line. `None` means "not mentioned".
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Given {
    pub train: Option<u64>,
    pub validation: Option<u64>,
    pub passes: Option<u32>,
    pub batch: Option<u32>,
    pub block: Option<u64>,
    pub first_rate: Option<f64>,
    pub last_rate: Option<f64>,
    pub decay: Option<f64>,
    pub lambda: Option<f64>,
    pub seed: Option<u64>,
}

impl Given {
    /// If the size of the validation set was not mentioned, takes the one that
    /// the data file's manifest names (`Manifests::validation_set`), if it does.
    pub fn or_validation(self, set: Option<u64>) -> Given {
        Given { validation: self.validation.or(set), ..self }
    }

    /// Fills in the defaults for a new run. There is no default seed: it has
    /// to be chosen, so that nobody forgets that it is part of the recipe.
    pub fn for_new_run(&self) -> Result<Settings, String> {
        let settings = Settings {
            train: self.train.unwrap_or(50_000_000),
            validation: self.validation.unwrap_or(1_000_000),
            passes: self.passes.unwrap_or(20),
            batch: self.batch.unwrap_or(16_384),
            block: self.block.unwrap_or(1 << 20),
            first_rate: self.first_rate.unwrap_or(0.001),
            last_rate: self.last_rate.unwrap_or(0.00001),
            decay: self.decay.unwrap_or(0.01),
            lambda: self.lambda.unwrap_or(1.0),
            seed: self.seed.ok_or("a new run needs --seed <number>")?,
        };
        settings.check()?;
        Ok(settings)
    }

    /// For a resumed run: whatever was mentioned must be the same as in the
    /// run being resumed. Changing a setting half way would give a network
    /// that no list of settings describes.
    pub fn must_agree_with(&self, saved: &Settings) -> Result<(), String> {
        fn same<T: PartialEq + std::fmt::Display>(flag: &str, given: Option<T>, saved: T) -> Result<(), String> {
            match given {
                Some(given) if given != saved => Err(format!(
                    "this run was started with {flag} {saved}, and a resumed run cannot change that to \
                     {given}. Leave {flag} out, or start a new run in another folder"
                )),
                _ => Ok(()),
            }
        }
        same("--train", self.train, saved.train)?;
        same("--val", self.validation, saved.validation)?;
        same("--passes", self.passes, saved.passes)?;
        same("--batch", self.batch, saved.batch)?;
        same("--block", self.block, saved.block)?;
        same("--lr", self.first_rate, saved.first_rate)?;
        same("--final-lr", self.last_rate, saved.last_rate)?;
        same("--decay", self.decay, saved.decay)?;
        same("--lambda", self.lambda, saved.lambda)?;
        same("--seed", self.seed, saved.seed)
    }
}

impl Settings {
    /// Refuses settings that make no sense.
    pub fn check(&self) -> Result<(), String> {
        let need = |fine: bool, what: &str| if fine { Ok(()) } else { Err(what.to_string()) };
        need(self.train >= 1, "--train must be at least 1")?;
        need(self.validation >= 1, "--val must be at least 1")?;
        need(self.passes >= 1, "--passes must be at least 1")?;
        need(self.batch >= 1, "--batch must be at least 1")?;
        need((1..=1 << 26).contains(&self.block), "--block must be between 1 and 67108864 (2 gigabytes)")?;
        need(
            self.first_rate > 0.0 && self.first_rate <= 1.0,
            "--lr must be above 0 and at most 1",
        )?;
        need(
            self.last_rate > 0.0 && self.last_rate <= self.first_rate,
            "--final-lr must be above 0 and not above --lr",
        )?;
        need((0.0..=1.0).contains(&self.decay), "--decay must be between 0 and 1")?;
        need((0.0..=1.0).contains(&self.lambda), "--lambda must be between 0 and 1")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn with_seed() -> Given {
        Given { seed: Some(5), ..Given::default() }
    }

    #[test]
    fn the_defaults_are_the_ones_in_the_design() {
        let settings = with_seed().for_new_run().unwrap();
        assert_eq!(
            settings,
            Settings {
                train: 50_000_000,
                validation: 1_000_000,
                passes: 20,
                batch: 16_384,
                block: 1_048_576,
                first_rate: 0.001,
                last_rate: 0.00001,
                decay: 0.01,
                lambda: 1.0,
                seed: 5,
            }
        );
    }

    #[test]
    fn the_seed_has_to_be_chosen() {
        assert!(Given::default().for_new_run().unwrap_err().contains("--seed"));
    }

    #[test]
    fn given_settings_replace_the_defaults() {
        let given = Given {
            train: Some(10),
            validation: Some(20),
            passes: Some(3),
            batch: Some(4),
            block: Some(50),
            first_rate: Some(0.5),
            last_rate: Some(0.25),
            decay: Some(0.0),
            lambda: Some(0.75),
            seed: Some(0),
        };
        let settings = given.for_new_run().unwrap();
        assert_eq!((settings.train, settings.validation, settings.passes), (10, 20, 3));
        assert_eq!((settings.batch, settings.block, settings.seed), (4, 50, 0));
        assert_eq!((settings.first_rate, settings.last_rate), (0.5, 0.25));
        assert_eq!((settings.decay, settings.lambda), (0.0, 0.75));
        assert!(given.must_agree_with(&settings).is_ok());
    }

    #[test]
    fn the_validation_set_of_the_data_file_is_the_default() {
        let validation = |given: Given, set| given.or_validation(set).for_new_run().unwrap().validation;
        assert_eq!(validation(with_seed(), Some(300)), 300);
        assert_eq!(validation(with_seed(), None), 1_000_000);
        // Whoever asks for another number gets it. Whether it makes sense is
        // up to `Split::respects`.
        let given = Given { validation: Some(20), ..with_seed() };
        assert_eq!(validation(given, Some(300)), 20);
        assert_eq!(validation(given, None), 20);
        // Nothing else is touched.
        assert_eq!(given.or_validation(Some(300)), given);
        assert_eq!(with_seed().or_validation(Some(300)), Given { validation: Some(300), ..with_seed() });
    }

    #[test]
    fn settings_that_make_no_sense_are_refused() {
        let bad = |change: &dyn Fn(&mut Given)| {
            let mut given = with_seed();
            change(&mut given);
            given.for_new_run().expect_err("this should have been refused")
        };
        assert!(bad(&|g| g.train = Some(0)).contains("--train"));
        assert!(bad(&|g| g.validation = Some(0)).contains("--val"));
        assert!(bad(&|g| g.passes = Some(0)).contains("--passes"));
        assert!(bad(&|g| g.batch = Some(0)).contains("--batch"));
        assert!(bad(&|g| g.block = Some(0)).contains("--block"));
        assert!(bad(&|g| g.block = Some(u64::MAX)).contains("--block"));
        assert!(bad(&|g| g.first_rate = Some(0.0)).contains("--lr"));
        assert!(bad(&|g| g.first_rate = Some(-0.1)).contains("--lr"));
        assert!(bad(&|g| g.first_rate = Some(f64::NAN)).contains("--lr"));
        assert!(bad(&|g| g.first_rate = Some(f64::INFINITY)).contains("--lr"));
        assert!(bad(&|g| g.last_rate = Some(0.0)).contains("--final-lr"));
        assert!(bad(&|g| g.last_rate = Some(0.002)).contains("--final-lr"));
        assert!(bad(&|g| g.last_rate = Some(f64::NAN)).contains("--final-lr"));
        assert!(bad(&|g| g.decay = Some(-0.01)).contains("--decay"));
        assert!(bad(&|g| g.decay = Some(f64::NAN)).contains("--decay"));
        assert!(bad(&|g| g.lambda = Some(1.01)).contains("--lambda"));
        assert!(bad(&|g| g.lambda = Some(f64::NAN)).contains("--lambda"));
    }

    #[test]
    fn a_resumed_run_cannot_change_a_setting() {
        let saved = with_seed().for_new_run().unwrap();
        // Mentioning nothing, or the same again, is fine.
        assert!(Given::default().must_agree_with(&saved).is_ok());
        assert!(with_seed().must_agree_with(&saved).is_ok());

        let nothing = Given::default();
        for (given, flag) in [
            (Given { train: Some(1), ..nothing }, "--train"),
            (Given { validation: Some(1), ..nothing }, "--val"),
            (Given { passes: Some(21), ..nothing }, "--passes"),
            (Given { batch: Some(1), ..nothing }, "--batch"),
            (Given { block: Some(1), ..nothing }, "--block"),
            (Given { first_rate: Some(0.01), ..nothing }, "--lr"),
            (Given { last_rate: Some(0.0001), ..nothing }, "--final-lr"),
            (Given { decay: Some(0.0), ..nothing }, "--decay"),
            (Given { lambda: Some(0.5), ..nothing }, "--lambda"),
            (Given { seed: Some(6), ..nothing }, "--seed"),
        ] {
            let error = given.must_agree_with(&saved).unwrap_err();
            assert!(error.contains(&format!("{flag} ")), "{error}");
        }
    }
}
