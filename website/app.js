/**
 * Nexus Studio - Interactive Website Frontend Logic
 */

document.addEventListener('DOMContentLoaded', () => {
  // 1. Theme Toggle Management
  const themeToggleBtn = document.getElementById('themeToggle');
  const htmlElement = document.documentElement;

  // Check stored theme or system preference
  const savedTheme = localStorage.getItem('nexus_theme');
  if (savedTheme) {
    htmlElement.setAttribute('data-theme', savedTheme);
  } else if (window.matchMedia && window.matchMedia('(prefers-color-scheme: light)').matches) {
    htmlElement.setAttribute('data-theme', 'light');
  } else {
    htmlElement.setAttribute('data-theme', 'dark');
  }

  if (themeToggleBtn) {
    themeToggleBtn.addEventListener('click', () => {
      const currentTheme = htmlElement.getAttribute('data-theme');
      const newTheme = currentTheme === 'light' ? 'dark' : 'light';
      htmlElement.setAttribute('data-theme', newTheme);
      localStorage.setItem('nexus_theme', newTheme);
    });
  }

  // 2. Mobile Navigation Toggle
  const hamburgerBtn = document.getElementById('hamburgerBtn');
  const navMenu = document.getElementById('navMenu');
  const navLinks = document.querySelectorAll('.nav-link');

  if (hamburgerBtn && navMenu) {
    hamburgerBtn.addEventListener('click', () => {
      hamburgerBtn.classList.toggle('open');
      navMenu.classList.toggle('open');
      const expanded = hamburgerBtn.classList.contains('open');
      hamburgerBtn.setAttribute('aria-expanded', expanded);
    });

    // Close menu when clicking nav links on mobile
    navLinks.forEach(link => {
      link.addEventListener('click', () => {
        hamburgerBtn.classList.remove('open');
        navMenu.classList.remove('open');
        hamburgerBtn.setAttribute('aria-expanded', 'false');
      });
    });
  }

  // Active navigation link highlighting on scroll
  const sections = document.querySelectorAll('section[id]');
  window.addEventListener('scroll', () => {
    const scrollY = window.pageYOffset;
    sections.forEach(section => {
      const sectionHeight = section.offsetHeight;
      const sectionTop = section.offsetTop - 100;
      const sectionId = section.getAttribute('id');
      const navLink = document.querySelector(`.nav-menu a[href="#${sectionId}"]`);

      if (navLink) {
        if (scrollY > sectionTop && scrollY <= sectionTop + sectionHeight) {
          navLinks.forEach(l => l.classList.remove('active'));
          navLink.classList.add('active');
        }
      }
    });
  });

  // 3. Animated Metrics Counter (IntersectionObserver)
  const metricNumbers = document.querySelectorAll('.metric-number');
  let animatedMetrics = false;

  const runCounter = (el) => {
    const target = parseInt(el.getAttribute('data-target'), 10);
    const suffix = el.getAttribute('data-suffix') || '';
    const duration = 2000; // 2 seconds
    const fps = 60;
    const steps = (duration / 1000) * fps;
    let currentStep = 0;

    const increment = target / steps;
    let currentVal = 0;

    const timer = setInterval(() => {
      currentStep++;
      currentVal += increment;
      if (currentStep >= steps) {
        currentVal = target;
        clearInterval(timer);
      }
      el.textContent = Math.floor(currentVal) + suffix;
    }, 1000 / fps);
  };

  const metricsSection = document.getElementById('metricsGrid');
  if (metricsSection && metricNumbers.length > 0) {
    const observerOptions = {
      root: null,
      threshold: 0.3
    };

    const metricsObserver = new IntersectionObserver((entries, observer) => {
      entries.forEach(entry => {
        if (entry.isIntersecting && !animatedMetrics) {
          animatedMetrics = true;
          metricNumbers.forEach(el => runCounter(el));
          observer.unobserve(entry.target);
        }
      });
    }, observerOptions);

    metricsObserver.observe(metricsSection);
  }

  // 4. Interactive Portfolio Project Filters
  const filterBtns = document.querySelectorAll('.filter-btn');
  const portfolioCards = document.querySelectorAll('.portfolio-card');

  filterBtns.forEach(btn => {
    btn.addEventListener('click', () => {
      // Update active state on buttons
      filterBtns.forEach(b => {
        b.classList.remove('active');
        b.setAttribute('aria-selected', 'false');
      });
      btn.classList.add('active');
      btn.setAttribute('aria-selected', 'true');

      const filterValue = btn.getAttribute('data-filter');

      portfolioCards.forEach(card => {
        const category = card.getAttribute('data-category');
        if (filterValue === 'all' || category === filterValue) {
          card.classList.remove('hide');
          card.classList.add('fade-in');
          setTimeout(() => card.classList.remove('fade-in'), 400);
        } else {
          card.classList.add('hide');
        }
      });
    });
  });

  // 5. Contact Form Validation & Submission
  const contactForm = document.getElementById('contactForm');
  if (contactForm) {
    const nameInput = document.getElementById('name');
    const emailInput = document.getElementById('email');
    const messageInput = document.getElementById('message');
    const successAlert = document.getElementById('formSuccessAlert');
    const submitBtn = document.getElementById('submitBtn');

    const isValidEmail = (email) => {
      return /^[^\s@]+@[^\s@]+\.[^\s@]+$/.test(email);
    };

    contactForm.addEventListener('submit', (e) => {
      e.preventDefault();
      let isValid = true;

      // Validate Name
      const nameGroup = nameInput.closest('.form-group');
      if (!nameInput.value.trim()) {
        nameGroup.classList.add('error');
        isValid = false;
      } else {
        nameGroup.classList.remove('error');
      }

      // Validate Email
      const emailGroup = emailInput.closest('.form-group');
      if (!emailInput.value.trim() || !isValidEmail(emailInput.value.trim())) {
        emailGroup.classList.add('error');
        isValid = false;
      } else {
        emailGroup.classList.remove('error');
      }

      // Validate Message
      const messageGroup = messageInput.closest('.form-group');
      if (!messageInput.value.trim() || messageInput.value.trim().length < 10) {
        messageGroup.classList.add('error');
        isValid = false;
      } else {
        messageGroup.classList.remove('error');
      }

      if (isValid) {
        // Simulate sending state
        submitBtn.disabled = true;
        submitBtn.style.opacity = '0.7';
        submitBtn.querySelector('span').textContent = 'Sending message...';

        setTimeout(() => {
          submitBtn.disabled = false;
          submitBtn.style.opacity = '1';
          submitBtn.querySelector('span').textContent = 'Send Message';
          contactForm.reset();
          successAlert.classList.remove('hidden');

          // Auto hide success alert after 6 seconds
          setTimeout(() => {
            successAlert.classList.add('hidden');
          }, 6000);
        }, 1000);
      }
    });

    // Real-time input error clearing on user typing
    [nameInput, emailInput, messageInput].forEach(input => {
      input.addEventListener('input', () => {
        const group = input.closest('.form-group');
        if (group.classList.contains('error')) {
          group.classList.remove('error');
        }
      });
    });
  }

  // Newsletter Form handler
  const newsletterForm = document.getElementById('newsletterForm');
  if (newsletterForm) {
    newsletterForm.addEventListener('submit', (e) => {
      e.preventDefault();
      const input = newsletterForm.querySelector('.newsletter-input');
      if (input && input.value.trim()) {
        const btn = newsletterForm.querySelector('button');
        const originalText = btn.textContent;
        btn.textContent = 'Subscribed!';
        btn.style.background = '#10b981';
        input.value = '';
        setTimeout(() => {
          btn.textContent = originalText;
          btn.style.background = '';
        }, 3000);
      }
    });
  }

  // 6. Footer Current Year
  const currentYearSpan = document.getElementById('currentYear');
  if (currentYearSpan) {
    currentYearSpan.textContent = new Date().getFullYear();
  }
});
